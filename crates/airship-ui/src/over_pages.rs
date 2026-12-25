//! What a window draws over the native views in it.
//!
//! A native view, such as a web view, lies over all that GPUI draws. So it cuts out of itself
//! what should show above it, and has to know where that is. Each window keeps one list of its
//! native views and of the layers over them, in the order in which it paints them.

use std::{
    cell::RefCell,
    collections::HashMap,
    panic::Location,
    rc::{Rc, Weak},
};

use gpui::{
    A11ySubtreeBuilder, App, Bounds, Corners, Element, ElementId, EntityId, Global,
    GlobalElementId, Hsla, InspectorElementId, LayoutId, Pixels, Role, StyleRefinement, Styled,
    Window, WindowId, accesskit::Node,
};

use crate::round_box::fit_radii;
use crate::round_clip::radii_of;

/// A rectangle with round corners in a window, and what is left of it there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HostPatch {
    /// In the coordinates of the window.
    pub bounds: Bounds<Pixels>,
    /// The part of `bounds` that shows. What is around it cuts off the rest.
    pub visible: Bounds<Pixels>,
    /// The radii of `bounds`.
    pub corners: Corners<Pixels>,
}

impl HostPatch {
    /// Of an element that is painted right now.
    #[doc(hidden)]
    pub fn painted(bounds: Bounds<Pixels>, corners: Corners<Pixels>, window: &Window) -> Self {
        Self {
            bounds,
            visible: bounds.intersect(&window.content_mask().bounds),
            corners,
        }
    }

    /// The corners as round as they fit in `bounds`.
    #[doc(hidden)]
    pub fn round_corners(&self) -> Corners<Pixels> {
        fit_radii(self.corners, self.bounds.size)
    }

    /// Whether some of `other` shows where some of this shows.
    #[doc(hidden)]
    pub fn meets(&self, other: &Self) -> bool {
        let common = self.visible.intersect(&other.visible);
        common.size.width > Pixels::ZERO && common.size.height > Pixels::ZERO
    }
}

/// A colour that lets through what is under it, over a native view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HostShade {
    pub patch: HostPatch,
    pub color: Hsla,
}

/// Keeps `element` above the pages and videos of messages that it is drawn over.
///
/// A page or a video is a native view, which lies over all that GPUI draws. Put this around a
/// menu, a dialog or any other layer of the app that may come over a message, and the native
/// view leaves out the place of the layer: it shows, with its round corners, and takes the
/// mouse. When the layer is no longer drawn the native view is whole again. Shadows of the
/// layer end at its edge.
///
/// `name` tells the layers in one element apart. Call it last, when the element has its style.
///
/// ```
/// # use airship_ui::over_pages;
/// # use gpui::{IntoElement, ParentElement, Styled, deferred, div, rgb};
/// fn menu() -> impl IntoElement {
///     let menu = div().absolute().rounded_md().bg(rgb(0xffffff)).child("Settings");
///     deferred(over_pages("menu", menu))
/// }
/// ```
pub fn over_pages<E: Element + Styled>(name: impl Into<ElementId>, element: E) -> OverPages<E> {
    OverPages {
        name: name.into(),
        kind: Kind::Layer,
        element,
    }
}

/// The same for an element that shows nothing of its own but its background `color`. A native
/// view is not cut there, it is to show the colour. What is in the element and is to be above
/// the pages needs an [`over_pages`] of its own.
#[doc(hidden)]
pub fn shade_over_pages<E: Element + Styled>(
    name: impl Into<ElementId>,
    element: E,
    color: Hsla,
) -> OverPages<E> {
    OverPages {
        name: name.into(),
        kind: if color.a < 1. {
            Kind::Shade(color)
        } else {
            Kind::Layer
        },
        element,
    }
}

/// The element of [`over_pages`].
pub struct OverPages<E> {
    name: ElementId,
    kind: Kind,
    element: E,
}

impl<E: Styled> Styled for OverPages<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.element.style()
    }
}

impl<E: Element + Styled> Element for OverPages<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.element.id()
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        self.element.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        self.element.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut Node) {
        self.element.write_a11y_info(node);
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        self.element.a11y_synthetic_children(prepaint, builder);
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.element.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        Layers::of(window, cx).begin_frame();
        self.element
            .prepaint(id, inspector, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let corners = radii_of(self.element.style(), bounds.size, window);
        let patch = HostPatch::painted(bounds, corners, window);
        // Before its content, so that a native view inside is above it.
        note(self.name.clone(), self.kind, patch, window, cx);
        self.element
            .paint(id, inspector, bounds, layout, prepaint, window, cx);
    }
}

/// The place of a native view in the paint order of its window.
#[doc(hidden)]
#[derive(Clone)]
pub struct NativePlace {
    layers: Rc<Layers>,
    id: EntityId,
}

impl NativePlace {
    /// Call it whenever an element with a native view in it is prepainted.
    pub fn prepaint(window: &Window, cx: &mut App) {
        Layers::of(window, cx).begin_frame();
    }

    /// Call it whenever that element is painted. `name` is unique in the element.
    pub fn paint(
        name: impl Into<ElementId>,
        patch: HostPatch,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        note(name.into(), Kind::Native, patch, window, cx)
    }

    /// The layers over it, as the last frame painted them.
    pub fn layers(&self) -> Vec<HostPatch> {
        let over = self.layers.over(self.id).into_iter();
        over.filter(|(kind, _)| *kind == Kind::Layer)
            .map(|(_, patch)| patch)
            .collect()
    }

    /// The colours over it that let it shine through, the lowest first.
    pub fn shades(&self) -> Vec<HostShade> {
        let over = self.layers.over(self.id).into_iter();
        over.filter_map(|(kind, patch)| match kind {
            Kind::Shade(color) => Some(HostShade { patch, color }),
            Kind::Native | Kind::Layer => None,
        })
        .collect()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Native,
    Layer,
    Shade(Hsla),
}

struct Entry {
    id: EntityId,
    kind: Kind,
    patch: HostPatch,
    is_painted: bool,
}

/// What a window shows of native views and layers, in paint order.
#[derive(Default)]
struct Layers(RefCell<Order>);

#[derive(Default)]
struct Order {
    entries: Vec<Entry>,
    /// Behind the entry that this frame painted last.
    next: usize,
}

#[derive(Default)]
struct Windows(HashMap<WindowId, Weak<Layers>>);

impl Global for Windows {}

impl Layers {
    fn of(window: &Window, cx: &mut App) -> Rc<Self> {
        let id = window.window_handle().window_id();
        let windows = &mut cx.default_global::<Windows>().0;
        if let Some(layers) = windows.get(&id).and_then(Weak::upgrade) {
            return layers;
        }
        windows.retain(|_, layers| layers.strong_count() > 0);
        let layers = Rc::new(Self::default());
        windows.insert(id, Rc::downgrade(&layers));
        layers
    }

    /// A window prepaints everything before it paints anything.
    fn begin_frame(&self) {
        let mut order = self.0.borrow_mut();
        order.next = 0;
        for entry in &mut order.entries {
            entry.is_painted = false;
        }
    }

    /// Whether anything about the entry is new.
    fn paint(&self, id: EntityId, kind: Kind, patch: HostPatch) -> bool {
        let mut order = self.0.borrow_mut();
        let known = order.entries.iter().position(|it| it.id == id);
        let old = known.map(|at| (order.entries[at].kind, order.entries[at].patch));
        let entry = Entry {
            id,
            kind,
            patch,
            is_painted: true,
        };
        match known {
            // A view that GPUI takes from its last frame paints nothing, and keeps its place.
            Some(at) if at >= order.next => {
                order.entries[at] = entry;
                order.next = at + 1;
            }
            known => {
                if let Some(at) = known {
                    order.entries.remove(at);
                }
                order.entries.push(entry);
                order.next = order.entries.len();
            }
        }
        old != Some((kind, patch))
    }

    fn remove(&self, id: EntityId) {
        self.0.borrow_mut().entries.retain(|it| it.id != id);
    }

    fn has_native(&self) -> bool {
        let order = self.0.borrow();
        order.entries.iter().any(|it| it.kind == Kind::Native)
    }

    /// Whether a native view was not painted in this frame, so that it has not heard of it.
    fn has_unpainted_native(&self) -> bool {
        let order = self.0.borrow();
        let mut entries = order.entries.iter();
        entries.any(|it| it.kind == Kind::Native && !it.is_painted)
    }

    fn over(&self, id: EntityId) -> Vec<(Kind, HostPatch)> {
        let order = self.0.borrow();
        let mut later = order.entries.iter().skip_while(|it| it.id != id);
        let Some(native) = later.next() else {
            return Vec::new();
        };
        later
            .filter(|it| it.kind != Kind::Native && it.patch.meets(&native.patch))
            .map(|it| (it.kind, it.patch))
            .collect()
    }
}

/// Exists for as long as one frame after the other paints the element.
struct Mark(Rc<Layers>);

fn note(
    name: ElementId,
    kind: Kind,
    patch: HostPatch,
    window: &mut Window,
    cx: &mut App,
) -> NativePlace {
    let layers = Layers::of(window, cx);
    let mark = window.use_keyed_state(name, cx, |window, cx| {
        let id = cx.entity_id();
        cx.on_release_in(window, move |mark: &mut Mark, window, _| {
            mark.0.remove(id);
            if kind != Kind::Native && mark.0.has_native() {
                window.refresh();
            }
        })
        .detach();
        Mark(layers.clone())
    });
    let id = mark.entity_id();
    if layers.paint(id, kind, patch) && kind != Kind::Native {
        let layers = layers.clone();
        window.defer(cx, move |window, _| {
            if layers.has_unpainted_native() {
                window.refresh();
            }
        });
    }
    NativePlace { layers, id }
}
