use airship_layout::model::{PagerIndicator, StoryIndicator, StorySource, StoryStyle, View};
use airship_ui::{FocusRing, focus_ring_layer, round_clip};
use gpui::{
    AnyElement, Context, Corners, DefiniteLength, ElementId, Window, div, prelude::*, px, relative,
};

use super::{Frame, Name, graphic, hugs, part_id};
use crate::scene_view::{SceneView, Under, note_front};
use crate::style::{self, Extent, Slot};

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
        window: &mut Window,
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
            let id: ElementId = (part_id(view.id, "dot"), dot.to_string()).into();
            // A click puts the focus here, but the tab key does not. The ring shows either way.
            let key = (id.clone(), "focus");
            let focus = window.use_keyed_state(key, cx, |_, cx| cx.focus_handle());
            let focus = focus.read(cx).clone();
            let is_marked = focus.is_focused(window);
            let ring =
                is_marked.then(|| focus_ring_layer(FocusRing::Auto, Corners::default(), px(0.)));
            div()
                .track_focus(&focus)
                .debug_selector(|| format!("dot {dot}"))
                .relative()
                .min_w_0()
                .map(|area| {
                    if has_height {
                        area.h_full()
                            .max_h(px(LARGEST_DOT))
                            .max_w(px(LARGEST_DOT))
                            .aspect_ratio(1.)
                    } else {
                        area.size(px(LARGEST_DOT))
                    }
                })
                .child(graphic::stack(id, layers))
                .children(ring)
                .into_any_element()
        });
        let dots: Vec<AnyElement> = dots.collect();
        let border = self.state.border(view.id);
        let corners = border.map_or(style::SQUARE, |it| it.corners());
        let line = border.and_then(|it| it.stroke_width).unwrap_or(0.);
        // The dots give way to what is around them, but the gaps do not.
        let least = spacing * (count + 1) as f32 + style::points(line * 2.);
        let around = div()
            .id(part_id(view.id, "dots"))
            .debug_selector(|| "dots".into())
            .focusable()
            .tab_stop(false)
            .relative()
            .flex()
            .map(|dots| {
                if self.is_rtl() {
                    dots.flex_row_reverse()
                } else {
                    dots.flex_row()
                }
            })
            .items_start()
            .min_w(least)
            .when(has_height, |dots| dots.h_full())
            .gap_x(spacing)
            .px(spacing);
        let around = note_front(around, view.id, Under::of(view), cx);
        let around = self
            .with_look(around, view, corners)
            .children(self.cover(view, slot.with_corners(style::SQUARE)))
            .children(dots);
        let around = round_clip(around).uncut_content(Some(Corners::default()));
        let mut frame = Frame::column(vec![around.into_any_element()]);
        frame.layout = frame.layout.flex_row().justify_center().items_start();
        frame.name = Name::Inside;
        frame.is_bare = true;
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
        let high = |part: f32| match slot.height {
            Extent::Hug => DefiniteLength::from(px(BAR * part)),
            _ => relative(part),
        };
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
                .h(high(if is_current { 1. } else { thin }))
                .bg(track_color)
                .child(bar.bg(progress_color))
                .into_any_element()
        });
        let mut frame = Frame::column(segments.collect());
        let spacing = style::points(spacing.unwrap_or_default().max(0.));
        let layout = frame.layout.items_center().gap_x(spacing);
        frame.layout = if is_rtl {
            layout.flex_row_reverse()
        } else {
            layout.flex_row()
        };
        frame.name = Name::Inside;
        self.frame(view, slot, frame, cx)
    }
}
