use std::ops::Range;

use gpui::{
    Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, point, px, size,
};

use super::{
    TextInput,
    buffer::{Edit, offset_from_utf16, offset_to_utf16},
    element::to_text,
};

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.buffer.range_from_utf16(&range);
        *adjusted_range = Some(self.buffer.range_to_utf16(&range));
        Some(self.text()[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.buffer.range_to_utf16(&self.buffer.selection()),
            reversed: self.buffer.is_reversed(),
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.buffer.range_from_utf16(&range);
        self.buffer.select(range.start, range.end);
        self.goal_x = None;
        self.selection_changed(window, cx);
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.buffer
            .marked()
            .map(|range| self.buffer.range_to_utf16(&range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.buffer.marked().is_some() {
            self.edit_in_view(window, cx, |buffer| buffer.commit());
        } else {
            self.edit(window, cx, |buffer| buffer.commit());
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_in_view(window, cx, |buffer| {
            let range = range
                .map(|range| buffer.range_from_utf16(&range))
                .or(buffer.marked())
                .unwrap_or(buffer.selection());
            buffer.replace(range, text, Edit::Typing)
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_in_view(window, cx, |buffer| {
            let range = range
                .map(|range| buffer.range_from_utf16(&range))
                .or(buffer.marked())
                .unwrap_or(buffer.selection());
            let selected = selected.map(|selected| {
                let start = offset_from_utf16(text, selected.start);
                start..offset_from_utf16(text, selected.end).max(start)
            });
            buffer.compose(range, text, selected);
            true
        });
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        element_bounds: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.current_layout()?;
        let range = self.buffer.range_from_utf16(&range);
        let origin = element_bounds.origin - self.scroll();
        let start = layout.position(range.start.into());
        let end = layout.position(range.end.into());
        let is_one_row = end.y == start.y;
        let left = if is_one_row {
            start.x.min(end.x)
        } else {
            start.x
        };
        let width = if is_one_row {
            (end.x - start.x).abs()
        } else {
            px(0.)
        };
        Some(Bounds::new(
            origin + point(left, start.y),
            size(width, window.line_height()),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let range = self.buffer.range_from_utf16(&range);
        let origin = element_bounds.origin - self.scroll();
        self.current_layout().map_or(Vec::new(), |layout| {
            layout
                .bounds_for_range(&range, layout.all_rows())
                .into_iter()
                .map(|row| row + origin)
                .collect()
        })
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let place = self.current_layout()?.place_at(to_text(position, self));
        Some(offset_to_utf16(self.text(), place.offset))
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(offset_to_utf16(self.text(), self.text().len()))
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        !self.disabled
    }
}
