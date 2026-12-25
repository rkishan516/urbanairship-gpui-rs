use airship_layout::model::{PagerIndicator, StoryIndicator, StorySource, StoryStyle, View};
use gpui::{AnyElement, Context, Role, SharedString, div, prelude::*, px, relative};

use super::{Frame, Name, graphic, hugs, part_id};
use crate::scene_view::SceneView;
use crate::style::{self, Slot};

/// A dot is as high as its view, but never higher than this.
const LARGEST_DOT: f32 = 32.;
const BAR: f32 = 6.;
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
        let spacing = style::points(indicator.spacing.max(0.));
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
                .min_w_0()
                .map(|area| {
                    if has_height {
                        area.h_full().max_h(px(LARGEST_DOT)).aspect_ratio(1.)
                    } else {
                        area.size(px(LARGEST_DOT))
                    }
                })
                .child(graphic::stack(id, layers))
                .into_any_element()
        });
        let mut frame = Frame::column(dots.collect()).with_role(Role::Image);
        let layout = frame
            .layout
            .items_start()
            .justify_center()
            .gap_x(spacing)
            .px(spacing);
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
        // The Web SDK takes no notice of the direction and the sizing.
        let StoryStyle::LinearProgress {
            spacing,
            progress_color,
            track_color,
            inactive_segment_scaler,
            ..
        } = &indicator.style;
        let Some(position) = self.state.pager(view.id) else {
            return self.frame(view, slot, Frame::column(Vec::new()), cx);
        };
        let is_rtl = self.is_rtl();
        let progress_color = style::hsla(self.state.color(progress_color));
        let track_color = style::hsla(self.state.color(track_color));
        let thin = inactive_segment_scaler.filter(|scale| *scale > 0.);
        let thin = thin.unwrap_or(INACTIVE_SCALE).min(1.) as f32;
        let shown = match indicator.source {
            StorySource::Pager => 0..position.path.len(),
            StorySource::CurrentPage => position.index..position.index + 1,
        };
        // Both sources show the current page.
        self.draws_progress |= position
            .durations
            .get(position.index)
            .is_some_and(Option::is_some);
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
            let bar = div().absolute().h_full().w(relative(filled));
            let bar = if is_rtl { bar.right_0() } else { bar.left_0() };
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h(relative(if is_current { 1. } else { thin }))
                .bg(track_color)
                .child(bar.bg(progress_color))
                .into_any_element()
        });
        let mut frame = Frame::column(segments.collect()).with_role(Role::Image);
        let spacing = style::points(spacing.unwrap_or_default().max(0.));
        let layout = frame.layout.items_center().gap_x(spacing);
        frame.layout = if is_rtl {
            layout.flex_row_reverse()
        } else {
            layout.flex_row()
        };
        if hugs(slot.height) {
            frame.layout = frame.layout.h(px(BAR));
        }
        frame.name = Name::Else(place(position.index, position.path.len()));
        self.frame(view, slot, frame, cx)
    }
}

/// Numbers alone, because the layout has no words for this.
fn place(index: usize, count: usize) -> SharedString {
    format!("{} / {count}", index + 1).into()
}
