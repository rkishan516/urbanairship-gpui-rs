//! A row of free width in which an item takes a part of that width.

use std::panic::Location;

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Refineable, Style, StyleRefinement, Window, px, relative,
    size,
};

/// An item, and the part of the row that it wants if it does not say how wide it is.
pub(super) type Share = (AnyElement, Option<f32>);

/// As wide as the items without a part need for theirs to be what the others leave, and no wider
/// than its room. Where every item is a part, it is as wide as their content.
pub(super) struct ShareRow {
    layout: StyleRefinement,
    gap: Pixels,
    items: Vec<Share>,
}

impl ShareRow {
    pub fn new(layout: StyleRefinement, gap: Pixels, items: Vec<Share>) -> Self {
        Self { layout, gap, items }
    }

    fn width(&self, ids: &[LayoutId], window: &mut Window, cx: &mut App) -> Pixels {
        let gaps = self.gap * self.items.len().saturating_sub(1) as f32;
        let parts: f32 = self.items.iter().filter_map(|(_, part)| *part).sum();
        let has_only_parts = self.items.iter().all(|(_, part)| part.is_some());
        let mut needed = gaps;
        for ((_, part), id) in self.items.iter().zip(ids) {
            if part.is_none() || has_only_parts {
                needed += width_of(*id, window, cx);
            }
        }
        if has_only_parts {
            needed
        } else {
            needed / (1. - parts).max(LEAST_REST)
        }
    }
}

/// The width that an item takes where it has all the room it wants.
fn width_of(id: LayoutId, window: &mut Window, cx: &mut App) -> Pixels {
    let room = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
    window.compute_layout(id, room, cx);
    let width = window.layout_bounds(id).size.width;
    // GPUI remembers where the item is until it is laid out again.
    window.compute_layout(id, room, cx);
    width
}

/// The part of a row that is left at least. A full one makes the row as wide as its room.
const LEAST_REST: f32 = 1e-3;

impl Element for ShareRow {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let items = self.items.iter_mut();
        let ids: Vec<LayoutId> = items
            .map(|(item, _)| item.request_layout(window, cx))
            .collect();
        let mut style = Style::default();
        style.refine(&self.layout);
        style.size.width = self.width(&ids, window, cx).into();
        style.max_size.width = relative(1.).into();
        style.min_size.width = px(0.).into();
        (window.request_layout(style, ids, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        for (item, _) in &mut self.items {
            item.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        for (item, _) in &mut self.items {
            item.paint(window, cx);
        }
    }
}
