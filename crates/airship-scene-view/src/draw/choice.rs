use airship_layout::model::{
    LabelRelation, NodeId, Score, ScoreStyle, ToggleLayout, ToggleLayoutKind, ToggleStyle, View,
    ViewKind,
};
use airship_layout::scene::SceneEvent;
use airship_ui::{Button, FocusRing};
use gpui::{
    AnyElement, Context, Div, ElementId, Hsla, MouseButton, Role, SharedString, Toggled, Window,
    div, prelude::*, px,
};

use super::squares::{Arrangement, Squares};
use super::{Frame, Name, filling, graphic, hugs, identifier, part_id};
use crate::scene_view::{SceneView, Under, note_front};
use crate::style::{self, Extent, Slot};

impl SceneView {
    pub(super) fn draw_toggle(
        &mut self,
        view: &View,
        style: &ToggleStyle,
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
                switch(is_on, style::hsla(self.state.color(color))).into_any_element()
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
            ToggleLayoutKind::Basic { .. } => Role::Switch,
            ToggleLayoutKind::Checkbox { .. } => Role::CheckBox,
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
        frame.layout = self.dim_when_off(frame.layout, view.id);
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
            // The score is dimmed as a whole.
            .opacity(1.)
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

/// The figure of the Web SDK. It fills the thumb while it is on, and the track
/// while it is off, and draws the other part as a line.
fn switch(is_on: bool, color: Hsla) -> Div {
    let thumb = div().absolute().top(px(6.)).size(px(20.)).rounded_full();
    let track = div().absolute().top(px(10.)).w(px(14.)).h(px(12.));
    let parts = if is_on {
        let line = track.border_t_2().border_l_2().border_b_2();
        [
            line.left_0().rounded_l(px(6.)).border_color(color),
            thumb.left(px(12.)).bg(color),
        ]
    } else {
        [
            thumb.left_0().border_2().border_color(color),
            track.left(px(18.)).rounded_r(px(6.)).bg(color),
        ]
    };
    div().flex_none().relative().size(px(32.)).children(parts)
}

fn score_id(node: NodeId, score: i64) -> ElementId {
    (part_id(node, "score"), score.to_string()).into()
}
