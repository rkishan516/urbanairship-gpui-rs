use airship_layout::model::View;
use airship_ui::{FocusRing, focus_ring_layer, shown_on_focus, shows_focus_ring};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Context, Corners, Element, ElementId, FocusHandle,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Role, Window, div,
    prelude::*, px,
};

use super::part_id;
use crate::scene_view::SceneView;

impl SceneView {
    /// The box of a pager controller is a tab stop in the Web SDK. It lies below its `content`,
    /// which covers its ring.
    pub(super) fn over_focus_box(
        &self,
        view: &View,
        content: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // It is a button already.
        if self.state.is_tappable(view.id) {
            return content;
        }
        let id = part_id(view.id, "controller");
        let focus = window.use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle());
        let focus: FocusHandle = focus.read(cx).clone();
        let is_marked = shows_focus_ring(&id, &focus, window, cx);
        let ring = is_marked.then(|| focus_ring_layer(FocusRing::Auto, Corners::default(), px(0.)));
        let layer = div()
            .id(id)
            .debug_selector(|| "controller".into())
            .relative()
            .size_full()
            .role(Role::Group)
            .track_focus(&focus.clone().tab_stop(true))
            .children(shown_on_focus(&focus, window, cx))
            .children(ring)
            .into_any_element();
        Layered { layer, content }.into_any_element()
    }
}

/// Puts `layer` below `content` and as large as it, without a part in the layout.
struct Layered {
    layer: AnyElement,
    content: AnyElement,
}

impl Element for Layered {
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
        (self.content.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let room = bounds.size.map(AvailableSpace::Definite);
        self.layer.prepaint_as_root(bounds.origin, room, window, cx);
        self.content.prepaint(window, cx);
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
        self.layer.paint(window, cx);
        self.content.paint(window, cx);
    }
}
