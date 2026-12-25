//! What a frame paints over the views of the host.

use std::cell::RefCell;
use std::rc::Rc;

use airship_layout::model::{ButtonContent, CornerRadius, NodeId, Rgba, View, ViewKind};
use airship_ui::{HostPatch, HostShade, NativePlace};
use gpui::{Corners, Hsla, IntoElement, Styled, WeakEntity, canvas};

use crate::scene_view::SceneView;
use crate::style::{self, points};

/// The scene that a view of the host is in, and the place it has there.
///
/// What lies over the window and is not drawn by GPUI, such as a native web view, hides what
/// the scene paints after it. Such a view cuts [`covers`](Self::covers) out of itself, and shows
/// the [`shades`](Self::shades) itself.
#[derive(Clone)]
pub struct HostPlace {
    scene: WeakEntity<SceneView>,
    node: NodeId,
    order: Rc<PaintOrder>,
}

impl HostPlace {
    pub(crate) fn new(scene: WeakEntity<SceneView>, node: NodeId, order: Rc<PaintOrder>) -> Self {
        Self { scene, node, order }
    }

    pub fn scene(&self) -> &WeakEntity<SceneView> {
        &self.scene
    }

    /// The shape that the last frame gave to the view. `None` when it did not paint it.
    pub fn shape(&self) -> Option<HostPatch> {
        self.order.shape(self.node)
    }

    /// What the last frame painted over the view: of the scene, its buttons, texts, pictures and
    /// everything with an opaque background, and then the [`layers`](Self::layers). A frame
    /// paints them after the view itself, so read them when it is over, for example with
    /// [`Window::defer`](gpui::Window::defer).
    pub fn covers(&self) -> Vec<HostPatch> {
        let mut covers = self.order.covers(self.node);
        covers.extend(self.layers());
        covers
    }

    /// What the last frame painted over the scene: other messages, all else that the SDK draws
    /// on top of the window, and the layers that the app named with
    /// [`over_pages`](airship_ui::over_pages). Read them when the frame is over. A frame follows
    /// when one of them comes, moves or goes.
    pub fn layers(&self) -> Vec<HostPatch> {
        let place = self.order.native_place(self.node);
        place.map_or_else(Vec::new, |place| place.layers())
    }

    /// The plain colours over the view that let it shine through, the lowest first: half
    /// transparent backgrounds of the scene, clear ones for its views without a background, and
    /// the shade behind a modal message.
    /// They take the mouse from the view where they are, also when nothing of the colour shows.
    /// Read them when the frame is over, as the [`covers`](Self::covers).
    pub fn shades(&self) -> Vec<HostShade> {
        let mut shades = self.order.shades(self.node);
        shades.extend(self.layer_shades());
        shades
    }

    /// Those of the [`shades`](Self::shades) that lie over the scene, as the
    /// [`layers`](Self::layers) do.
    pub fn layer_shades(&self) -> Vec<HostShade> {
        let place = self.order.native_place(self.node);
        place.map_or_else(Vec::new, |place| place.shades())
    }
}

/// What one frame painted, in order.
#[derive(Default)]
pub(crate) struct PaintOrder(RefCell<Vec<Painted>>);

struct Painted {
    part: Part,
    patch: HostPatch,
}

enum Part {
    Host(NodeId, NativePlace),
    Cover,
    Shade(Hsla),
}

/// What a marker stands for.
#[derive(Clone, Copy)]
pub(crate) enum Mark {
    /// The view of the host.
    Host(NodeId),
    /// Something that hides what is under it.
    Cover,
    /// A colour that lets through what is under it.
    Shade(Hsla),
}

impl Mark {
    /// A view that shows nothing. It takes the mouse all the same, as in the Web SDK.
    pub const CLEAR: Self = Self::Shade(gpui::transparent_black());
}

/// What `color` does to a view of the host under it.
pub(crate) fn mark_of(color: Rgba) -> Mark {
    if color.alpha >= 1. {
        Mark::Cover
    } else {
        Mark::Shade(style::hsla(color))
    }
}

impl Painted {
    fn is_of(&self, node: NodeId) -> bool {
        matches!(self.part, Part::Host(host, _) if host == node)
    }
}

impl PaintOrder {
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    /// Notes what its parent is, when that is painted. It takes no room and no clicks.
    ///
    /// `border` is the width of the parent's border, which GPUI keeps free of children.
    pub fn marker(
        self: &Rc<Self>,
        mark: Mark,
        corners: CornerRadius,
        border: f64,
    ) -> impl IntoElement + use<> {
        let order = self.clone();
        canvas(
            move |_, window, cx| {
                if matches!(mark, Mark::Host(_)) {
                    NativePlace::prepaint(window, cx);
                }
            },
            move |bounds, _, window, cx| {
                let corners = Corners {
                    top_left: points(corners.top_left),
                    top_right: points(corners.top_right),
                    bottom_right: points(corners.bottom_right),
                    bottom_left: points(corners.bottom_left),
                };
                let patch = HostPatch::painted(bounds.dilate(points(border)), corners, window);
                let part = match mark {
                    Mark::Host(node) => {
                        let name = ("host", node.as_u64());
                        Part::Host(node, NativePlace::paint(name, patch, window, cx))
                    }
                    Mark::Cover => Part::Cover,
                    Mark::Shade(color) => Part::Shade(color),
                };
                order.0.borrow_mut().push(Painted { part, patch });
            },
        )
        .absolute()
        .inset_0()
    }

    fn shape(&self, node: NodeId) -> Option<HostPatch> {
        let painted = self.0.borrow();
        let host = painted.iter().find(|it| it.is_of(node))?;
        Some(host.patch)
    }

    fn native_place(&self, node: NodeId) -> Option<NativePlace> {
        let painted = self.0.borrow();
        painted.iter().find_map(|it| match &it.part {
            Part::Host(host, place) if *host == node => Some(place.clone()),
            _ => None,
        })
    }

    fn covers(&self, node: NodeId) -> Vec<HostPatch> {
        self.over(node, |it| match it.part {
            Part::Cover => Some(it.patch),
            _ => None,
        })
    }

    fn shades(&self, node: NodeId) -> Vec<HostShade> {
        self.over(node, |it| match it.part {
            Part::Shade(color) => Some(HostShade {
                patch: it.patch,
                color,
            }),
            _ => None,
        })
    }

    fn over<T>(&self, node: NodeId, pick: impl Fn(&Painted) -> Option<T>) -> Vec<T> {
        let painted = self.0.borrow();
        let mut later = painted.iter().skip_while(|it| !it.is_of(node));
        let Some(host) = later.next() else {
            return Vec::new();
        };
        later
            .filter(|it| it.patch.meets(&host.patch))
            .filter_map(pick)
            .collect()
    }
}

/// Whether a view of this kind shows something of its own. The others only hold what is in
/// them: without a background, one that is as large as a video must not hide it.
pub(crate) fn shows_itself(view: &View) -> bool {
    match &view.kind {
        ViewKind::Button(it) => !matches!(it.content, ButtonContent::Layout { .. }),
        ViewKind::Media(_)
        | ViewKind::Label(_)
        | ViewKind::StackImageView(_)
        | ViewKind::IconView(_)
        | ViewKind::WebView(_)
        | ViewKind::CustomView(_)
        | ViewKind::PagerIndicator(_)
        | ViewKind::StoryIndicator(_)
        | ViewKind::Checkbox(_)
        | ViewKind::RadioInput(_)
        | ViewKind::Toggle(_)
        | ViewKind::Score(_)
        | ViewKind::TextInput(_)
        | ViewKind::Dropdown(_) => true,
        ViewKind::Container(_)
        | ViewKind::LinearLayout(_)
        | ViewKind::Grid(_)
        | ViewKind::ScrollLayout(_)
        | ViewKind::Empty
        | ViewKind::Pager(_)
        | ViewKind::PagerController(_)
        | ViewKind::FormController(_)
        | ViewKind::StateController(_)
        | ViewKind::VideoController(_)
        | ViewKind::CheckboxController(_)
        | ViewKind::RadioController(_)
        | ViewKind::ScoreController(_)
        | ViewKind::AsyncViewController(_)
        | ViewKind::ToggleLayout(_)
        | ViewKind::Unsupported(_) => false,
    }
}
