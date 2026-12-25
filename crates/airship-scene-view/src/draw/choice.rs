use airship_layout::model::{
    LabelRelation, NodeId, Score, ScoreStyle, ToggleLayout, ToggleLayoutKind, ToggleStyle, View,
    ViewKind,
};
use airship_layout::scene::SceneEvent;
use airship_ui::Button;
use gpui::{
    AnyElement, Context, ElementId, MouseButton, Role, SharedString, Toggled, Window, div,
    prelude::*, px, white,
};

use super::squares::{Arrangement, Squares};
use super::{Frame, Name, filling, graphic, hugs, identifier, part_id};
use crate::scene_view::SceneView;
use crate::style::{self, Extent, Slot};

const SWITCH_WIDTH: f32 = 48.;
const SWITCH_HEIGHT: f32 = 28.;
const THUMB_GAP: f32 = 3.;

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
            spacing,
            bindings,
            wrapping,
            ..
        } = &score.style;
        // A layout from the server could ask for any number of them.
        let numbers = score.style.numbers().into_iter().flatten();
        let numbers: Vec<i64> = numbers.take(MOST_SCORES).collect();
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
                .aria_position_in_set(index + 1)
                .aria_size_of_set(count);
            item.style().refine(&self.text_style(&appearance, cx));
            items.push(
                item.relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size_full()
                    .child(graphic::stack((id, "mark"), layers))
                    .child(div().relative().child(number.to_string()))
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
        let mut slot = slot;
        if hugs(slot.width) && wrapping.is_none() {
            slot.width = Extent::Part(1.);
        }
        let mut frame = Frame::column(vec![squares.into_any_element()]).with_role(Role::RadioGroup);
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
        Button::new(id)
            .role(Role::RadioButton)
            .aria_label(score.to_string())
            .debug_selector(|| format!("score-{score}"))
            .disabled(!self.state.is_enabled(node))
            .focus_ring(self.focus_ring())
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
