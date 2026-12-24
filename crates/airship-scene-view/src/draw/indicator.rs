use airship_layout::model::{
    Direction, PagerIndicator, StoryIndicator, StorySizing, StorySource, StoryStyle, View,
};
use gpui::{AnyElement, Context, Role, SharedString, div, prelude::*, px, relative};

use super::{Frame, Name, graphic, hugs, part_id};
use crate::scene_view::SceneView;
use crate::style::{self, Slot};

const DOT: f32 = 12.;
const BAR: f32 = 4.;
const BAR_SPACING: f64 = 10.;
const INACTIVE_SCALE: f64 = 0.5;

impl SceneView {
    pub(super) fn draw_pager_indicator(
        &mut self,
        view: &View,
        indicator: &PagerIndicator,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let position = self.state.pager(view.id);
        let (index, count) = position.map_or((0, 0), |it| (it.index, it.path.len()));
        let has_height = !hugs(slot.height);
        let dots = (0..count).map(|dot| {
            let binding = if dot == index {
                &indicator.bindings.selected
            } else {
                &indicator.bindings.unselected
            };
            let layers = graphic::binding(binding, &self.state);
            let id = (part_id(view.id, "dot"), dot.to_string());
            div()
                .relative()
                .flex_none()
                .map(|area| {
                    if has_height {
                        area.h_full().aspect_ratio(1.)
                    } else {
                        area.size(px(DOT))
                    }
                })
                .child(graphic::stack(id, layers))
                .into_any_element()
        });
        let mut frame = Frame::column(dots.collect()).with_role(Role::Image);
        let layout = frame
            .layout
            .items_center()
            .justify_center()
            .gap_x(style::points(indicator.spacing.max(0.)));
        frame.layout = if self.is_rtl() {
            layout.flex_row_reverse()
        } else {
            layout.flex_row()
        };
        frame.name = Name::Else(place(index, count));
        self.frame(view, slot, frame, cx)
    }

    pub(super) fn draw_story_indicator(
        &mut self,
        view: &View,
        indicator: &StoryIndicator,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let StoryStyle::LinearProgress {
            direction,
            sizing,
            spacing,
            progress_color,
            track_color,
            inactive_segment_scaler,
        } = &indicator.style;
        let Some(position) = self.state.pager(view.id) else {
            return self.frame(view, slot, Frame::column(Vec::new()), cx);
        };
        let is_horizontal = *direction == Direction::Horizontal;
        let is_rtl = self.is_rtl();
        let progress_color = style::hsla(self.state.color(progress_color));
        let track_color = style::hsla(self.state.color(track_color));
        let thin = inactive_segment_scaler.unwrap_or(INACTIVE_SCALE);
        let thin = thin.clamp(0., 1.) as f32;
        let shown = match indicator.source {
            StorySource::Pager => 0..position.path.len(),
            StorySource::CurrentPage => position.index..position.index + 1,
        };
        // Both sources show the current page.
        self.draws_progress |= position
            .durations
            .get(position.index)
            .is_some_and(Option::is_some);
        let longest = position
            .durations
            .iter()
            .flatten()
            .fold(0., |a: f64, b| a.max(*b));
        let segments = shown.map(|segment| {
            let duration = position.durations.get(segment).copied().flatten();
            let is_current = segment == position.index;
            let filled = match segment.cmp(&position.index) {
                std::cmp::Ordering::Less => 1.,
                std::cmp::Ordering::Greater => 0.,
                // A page without a clock is as good as done.
                std::cmp::Ordering::Equal if duration.is_none() => 1.,
                std::cmp::Ordering::Equal => position.progress as f32,
            };
            let weight = match sizing {
                StorySizing::Equal => 1.,
                StorySizing::PageDuration if longest > 0. => {
                    (duration.unwrap_or(longest) / longest).max(0.05) as f32
                }
                StorySizing::PageDuration => 1.,
            };
            let thickness = relative(if is_current { 1. } else { thin });
            let track = div()
                .relative()
                .overflow_hidden()
                .rounded_full()
                .bg(track_color);
            let bar = div().absolute().rounded_full().bg(progress_color);
            let bar = if is_horizontal {
                let bar = bar.h_full().w(relative(filled));
                if is_rtl { bar.right_0() } else { bar.left_0() }
            } else {
                bar.top_0().w_full().h(relative(filled))
            };
            let track = if is_horizontal {
                track.w_full().h(thickness)
            } else {
                track.h_full().w(thickness)
            };
            let mut segment = div()
                .flex()
                .items_center()
                .justify_center()
                .min_w_0()
                .min_h_0()
                .when(is_horizontal, |segment| segment.h_full())
                .when(!is_horizontal, |segment| segment.w_full())
                .child(track.child(bar));
            segment.style().flex_grow = Some(weight);
            segment.style().flex_basis = Some(relative(0.).into());
            segment.into_any_element()
        });
        let mut frame = Frame::column(segments.collect()).with_role(Role::Image);
        let spacing = style::points(spacing.unwrap_or(BAR_SPACING).max(0.));
        frame.layout = match (is_horizontal, is_rtl) {
            (true, false) => frame.layout.flex_row().gap_x(spacing),
            (true, true) => frame.layout.flex_row_reverse().gap_x(spacing),
            (false, _) => frame.layout.gap_y(spacing),
        };
        if is_horizontal && hugs(slot.height) {
            frame.layout = frame.layout.h(px(BAR));
        }
        if !is_horizontal && hugs(slot.width) {
            frame.layout = frame.layout.w(px(BAR));
        }
        frame.name = Name::Else(place(position.index, position.path.len()));
        self.frame(view, slot, frame, cx)
    }
}

/// Numbers alone, because the layout has no words for this.
fn place(index: usize, count: usize) -> SharedString {
    format!("{} / {count}", index + 1).into()
}
