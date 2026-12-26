//! A scene on its way out, which the pointer goes through.

use gpui::{
    AnyElement, App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId,
    LayoutId, Pixels, Window, prelude::*,
};

/// Draws `element`, and lets the pointer through all of it if `is_passable`.
pub(super) fn passable(is_passable: bool, element: impl IntoElement) -> Passable {
    Passable {
        is_passable,
        element: element.into_any_element(),
    }
}

pub(super) struct Passable {
    is_passable: bool,
    element: AnyElement,
}

impl Element for Passable {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.element.request_layout(window, cx), ())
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
        // GPUI cuts the place that takes the pointer by the mask of this phase, and what shows by
        // the mask of the next one.
        let nowhere = self.is_passable.then(|| ContentMask {
            bounds: Bounds::default(),
        });
        window.with_content_mask(nowhere, |window| self.element.prepaint(window, cx));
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
        self.element.paint(window, cx);
    }
}
