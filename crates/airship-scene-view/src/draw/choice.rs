use airship_layout::model::{
    LabelRelation, NodeId, Score, ScoreStyle, ToggleLayout, ToggleLayoutKind, ToggleStyle, View,
    ViewKind,
};
use airship_layout::scene::SceneEvent;
use airship_ui::{Button, FocusRing};
use gpui::{
    AnyElement, Context, ElementId, MouseButton, Role, SharedString, Toggled, Window, div,
    prelude::*, px, white,
};

use super::{Frame, Name, filling, graphic, hugs, identifier, part_id};
use crate::scene_view::{SceneView, Under, note_front};
use crate::style::{self, Slot};

const SWITCH_WIDTH: f32 = 48.;
const SWITCH_HEIGHT: f32 = 28.;
const THUMB_GAP: f32 = 3.;

/// The least height of a score that is as high as its numbers need.
const SCORE_HEIGHT: f64 = 32.;

impl SceneView {
    pub(super) fn draw_toggle(
        &mut self,
        view: &View,
        style: &ToggleStyle,
        role: Role,
        slot: Slot,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_on = self.state.is_selected(view.id);
        let control = match style {
            ToggleStyle::Switch { toggle_colors } => {
                let color = if is_on {
                    &toggle_colors.on
                } else {
                    &toggle_colors.off
                };
                let thumb = px(SWITCH_HEIGHT - 2. * THUMB_GAP);
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .w(px(SWITCH_WIDTH))
                    .h(px(SWITCH_HEIGHT))
                    .px(px(THUMB_GAP))
                    .rounded_full()
                    .bg(style::hsla(self.state.color(color)))
                    .when(is_on != self.is_rtl(), |track| track.justify_end())
                    .child(div().size(thumb).rounded_full().bg(white()).shadow_sm())
                    .into_any_element()
            }
            ToggleStyle::Checkbox { bindings } => {
                let binding = if is_on {
                    &bindings.selected
                } else {
                    &bindings.unselected
                };
                let layers = graphic::binding(binding, &self.state);
                let side = graphic::DEFAULT_SIDE;
                filling(slot)
                    .apply(div())
                    .relative()
                    .when(hugs(slot.width), |area| area.w(side))
                    .when(hugs(slot.height), |area| area.h(side))
                    .child(graphic::stack(part_id(view.id, "mark"), layers))
                    .into_any_element()
            }
        };
        let mut frame = Frame::column(vec![control]).with_role(role);
        frame.layout = frame.layout.items_center().justify_center();
        frame.toggled = Some(is_on);
        if let Some(name) = self.name_from_label(view, LabelRelation::Labels) {
            frame.name = Name::Else(name);
        }
        self.frame(view, slot, frame, cx)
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
        let mut children = self.draw_backdrops(view.id, &toggle.backgrounds, inside, cx);
        children.extend(self.draw(&toggle.view, inside, window, cx));
        let mut frame = Frame::column(children).with_role(match toggle.kind {
            ToggleLayoutKind::Basic { .. } | ToggleLayoutKind::Checkbox { .. } => Role::CheckBox,
            ToggleLayoutKind::Radio { .. } | ToggleLayoutKind::Score { .. } => Role::RadioButton,
        });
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
            start,
            end,
            spacing,
            bindings,
            wrapping,
        } = &score.style;
        // A layout from the server could ask for any number of them.
        let numbers: Vec<i64> = (*start..=*end).take(MOST_SCORES).collect();
        let per_line = wrapping
            .as_ref()
            .and_then(|it| it.max_items_per_line)
            .map_or(numbers.len(), |most| most as usize)
            .clamp(1, MOST_SCORES);
        let wraps_freely = wrapping
            .as_ref()
            .is_some_and(|it| it.max_items_per_line.is_none());
        let selected = self.state.score(view.id);
        let count = numbers.len();
        let is_rtl = self.is_rtl();
        let gap = style::points(spacing.max(0.));
        let mut rows = Vec::new();
        for (row_index, row) in numbers.chunks(per_line).enumerate() {
            let mut line = div()
                .flex()
                .gap_x(gap)
                .w_full()
                .when(is_rtl, |line| line.flex_row_reverse())
                .when(!hugs(slot.height), |line| line.flex_1().min_h_0())
                .when(wraps_freely, |line| line.flex_wrap().gap_y(gap));
            for (index, number) in row.iter().enumerate() {
                let is_selected = selected == Some(*number);
                let binding = if is_selected {
                    &bindings.selected
                } else {
                    &bindings.unselected
                };
                let appearance = binding.text_appearance.clone().unwrap_or_default();
                let height = (self.font_size(&appearance) * 2.4).max(SCORE_HEIGHT);
                let layers = graphic::binding(binding, &self.state);
                let id = score_id(view.id, *number);
                let place = row_index * per_line + index + 1;
                let mut item = self
                    .score_button(view.id, *number, id.clone(), cx)
                    .aria_toggled(Toggled::from(is_selected))
                    .aria_position_in_set(place)
                    .aria_size_of_set(count);
                item.style().refine(&self.text_style(&appearance, cx));
                line = line.child(
                    item.relative()
                        .flex()
                        .items_center()
                        .justify_center()
                        .map(|item| {
                            if wraps_freely {
                                item.flex_none().w(style::points(height))
                            } else {
                                item.flex_1().min_w_0()
                            }
                        })
                        .when(hugs(slot.height), |item| item.h(style::points(height)))
                        .child(graphic::stack((id, "mark"), layers))
                        .child(div().relative().child(number.to_string())),
                );
            }
            // The last line keeps the item width of the others.
            for _ in row.len()..per_line {
                line = line.child(div().flex_1().min_w_0());
            }
            rows.push(line.into_any_element());
        }
        let mut frame = Frame::column(rows).with_role(Role::RadioGroup);
        let line_spacing = wrapping.as_ref().map_or(0., |it| it.line_spacing.max(0.));
        frame.layout = frame.layout.gap_y(style::points(line_spacing));
        if let Some(name) = self.name_from_label(view, LabelRelation::Labels) {
            frame.name = Name::Else(name);
        }
        self.frame(view, slot, frame, cx)
    }

    fn score_button(
        &self,
        node: NodeId,
        score: i64,
        id: ElementId,
        cx: &mut Context<Self>,
    ) -> Button {
        note_front(Button::new(id), node, Under::Control, cx)
            .role(Role::RadioButton)
            .aria_label(score.to_string())
            .debug_selector(|| format!("score-{score}"))
            .disabled(!self.state.is_enabled(node))
            .focus_ring(FocusRing::Auto)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::take_press))
            .on_click(cx.listener(move |this, _, window, cx| {
                let event = SceneEvent::ScoreSelected { input: node, score };
                this.apply(event, window, cx);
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

const MOST_SCORES: usize = 100;

fn score_id(node: NodeId, score: i64) -> ElementId {
    (part_id(node, "score"), score.to_string()).into()
}
