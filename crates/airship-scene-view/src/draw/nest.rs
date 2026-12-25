//! Boxes around a view that only lay it out.
//!
//! GPUI draws an element from within the one around it. A `div` for each of these boxes would
//! take a debug build through most of a small stack in a deep scene.

use std::panic::Location;

use airship_ui::Layer;
use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, Hitbox, InspectorElementId,
    IntoElement, LayoutId, Pixels, Refineable, Style, StyleRefinement, Window,
};

/// A view in boxes that have a layout but no look.
pub(super) struct Nest {
    view: AnyElement,
    /// Each around the one before.
    boxes: Vec<StyleRefinement>,
    layer: Option<LayerAround>,
}

struct LayerAround {
    layer: Layer,
    /// How many of the boxes the layer covers.
    boxes: usize,
}

impl Nest {
    pub fn new(view: AnyElement) -> Self {
        Self {
            view,
            boxes: Vec::new(),
            layer: None,
        }
    }

    /// Puts a box with this layout around all.
    pub fn within(mut self, layout: StyleRefinement) -> Self {
        self.boxes.push(layout);
        self
    }

    /// Makes what is there by now one of the layers that lie over each other.
    pub fn into_layer(mut self, layer: Layer) -> Self {
        let boxes = self.boxes.len();
        self.layer = Some(LayerAround { layer, boxes });
        self
    }

    pub fn finish(self) -> AnyElement {
        if self.boxes.is_empty() && self.layer.is_none() {
            self.view
        } else {
            self.into_any_element()
        }
    }
}

#[inline(never)]
fn lay_out(
    layout: &StyleRefinement,
    inner: LayoutId,
    window: &mut Window,
    cx: &mut App,
) -> LayoutId {
    let mut style = Style::default();
    style.refine(layout);
    window.request_layout(style, [inner], cx)
}

impl Element for Nest {
    /// What the layer covers.
    type RequestLayoutState = Option<LayoutId>;
    type PrepaintState = Option<(Bounds<Pixels>, Option<Hitbox>)>;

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
    ) -> (LayoutId, Option<LayoutId>) {
        let mut ids = vec![self.view.request_layout(window, cx)];
        for layout in &self.boxes {
            ids.push(lay_out(layout, ids[ids.len() - 1], window, cx));
        }
        let covered = self.layer.as_ref().map(|around| ids[around.boxes]);
        (ids[ids.len() - 1], covered)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        covered: &mut Option<LayoutId>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let covered = covered.map(|id| window.layout_bounds(id));
        let placed = self.layer.as_ref().zip(covered);
        let placed =
            placed.map(|(around, bounds)| (bounds, around.layer.insert_hitbox(bounds, window)));
        self.view.prepaint(window, cx);
        placed
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Option<LayoutId>,
        placed: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some((around, (bounds, hitbox))) = self.layer.as_ref().zip(placed.as_ref()) {
            around.layer.listen(*bounds, hitbox.as_ref(), window);
        }
        self.view.paint(window, cx);
    }
}
