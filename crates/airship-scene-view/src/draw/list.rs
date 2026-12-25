//! Lists and their items, as assistive technology sees them.

use std::panic::Location;

use airship_layout::model::{LayoutRole, NodeId, View, ViewKind};
use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Role, StatefulInteractiveElement, Window, accesskit::Node,
};

use super::part_id;
use crate::scene_view::SceneView;

impl SceneView {
    /// How many items the list `view` shows, or `None` if it is no list.
    pub(super) fn list_length(&self, view: &View) -> Option<usize> {
        let items = is_list(view).then(|| list_items(view))?;
        let shown = items.into_iter().flatten();
        Some(shown.filter(|item| self.state.is_visible(*item)).count())
    }

    /// Gives the list items in `layout` their places. Each of them takes its own
    /// with [`as_list_item`](Self::as_list_item).
    pub(super) fn number_items(&mut self, layout: &View) {
        let items = list_items(layout);
        if items.iter().all(Option::is_none) {
            return;
        }
        let order = self.state.item_order(layout.id).into_iter();
        let shown = order
            .filter_map(|index| *items.get(index)?)
            .filter(|item| self.state.is_visible(*item));
        let is_list = is_list(layout);
        let places = shown.enumerate();
        self.list_places
            .extend(places.map(|(place, item)| (item, is_list.then_some(place))));
    }

    /// Makes `content`, which shows `view`, an item of a list if it is one.
    pub(super) fn as_list_item(&mut self, view: &View, content: AnyElement) -> AnyElement {
        let Some(place) = self.list_places.remove(&view.id) else {
            return content;
        };
        ListItem {
            id: part_id(view.id, "item"),
            place,
            content,
        }
        .into_any_element()
    }
}

/// Says that `element` is a list of this many items.
pub(super) fn as_list<E: StatefulInteractiveElement>(element: E, length: usize) -> E {
    element.role(Role::List).aria_size_of_set(length)
}

fn is_list(view: &View) -> bool {
    let role = match &view.kind {
        ViewKind::LinearLayout(it) => it.accessibility_role,
        ViewKind::Grid(it) => it.accessibility_role,
        _ => None,
    };
    role == Some(LayoutRole::ListView)
}

/// For each item of `layout` its view, if it is an item of a list.
fn list_items(layout: &View) -> Vec<Option<NodeId>> {
    match &layout.kind {
        ViewKind::LinearLayout(it) => {
            let items = it.items.iter();
            let views = items.map(|item| item.accessibility_role.map(|_| item.view.id));
            views.collect()
        }
        ViewKind::Grid(it) if is_list(layout) => {
            it.items.iter().map(|item| Some(item.view.id)).collect()
        }
        _ => Vec::new(),
    }
}

/// Adds an item to the tree of assistive technology and nothing to the layout.
struct ListItem {
    id: ElementId,
    /// Which one of its list it is, counted from 0.
    place: Option<usize>,
    content: AnyElement,
}

impl Element for ListItem {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(Role::ListItem)
    }

    fn write_a11y_info(&self, node: &mut Node) {
        if let Some(place) = self.place {
            node.set_position_in_set(place);
        }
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
        _: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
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
        self.content.paint(window, cx);
    }
}
