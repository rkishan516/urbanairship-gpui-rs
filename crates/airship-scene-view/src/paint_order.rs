//! What a frame paints over the views of the host.

use std::cell::RefCell;
use std::rc::Rc;

use airship_layout::model::{ButtonContent, CornerRadius, NodeId, View, ViewKind};
use gpui::{Bounds, Corners, IntoElement, Pixels, Styled, WeakEntity, Window, canvas};

use crate::scene_view::SceneView;
use crate::style::points;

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
    fn painted(bounds: Bounds<Pixels>, corners: CornerRadius, window: &Window) -> Self {
        Self {
            bounds,
            visible: bounds.intersect(&window.content_mask().bounds),
            corners: Corners {
                top_left: points(corners.top_left),
                top_right: points(corners.top_right),
                bottom_right: points(corners.bottom_right),
                bottom_left: points(corners.bottom_left),
            },
        }
    }
}

/// The scene that a view of the host is in, and the place it has there.
///
/// What lies over the window and is not drawn by GPUI, such as a native web view, hides what
/// the scene paints after it. Such a view cuts [`covers`](Self::covers) out of itself.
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

    /// What the last frame painted over the view: buttons, texts, pictures and everything with
    /// an opaque background. A frame paints them after the view itself, so read them when it is
    /// over, for example with [`Window::defer`].
    ///
    /// What the app draws over the scene is not among them.
    pub fn covers(&self) -> Vec<HostPatch> {
        self.order.covers(self.node)
    }
}

/// What one frame painted, in order.
#[derive(Default)]
pub(crate) struct PaintOrder(RefCell<Vec<Painted>>);

struct Painted {
    /// The view of the host, or `None` for something that hides what is under it.
    host: Option<NodeId>,
    patch: HostPatch,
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
        host: Option<NodeId>,
        corners: CornerRadius,
        border: f64,
    ) -> impl IntoElement + use<> {
        let order = self.clone();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let patch = HostPatch::painted(bounds.dilate(points(border)), corners, window);
                order.0.borrow_mut().push(Painted { host, patch });
            },
        )
        .absolute()
        .inset_0()
    }

    fn shape(&self, node: NodeId) -> Option<HostPatch> {
        let painted = self.0.borrow();
        let host = painted.iter().find(|it| it.host == Some(node))?;
        Some(host.patch)
    }

    fn covers(&self, node: NodeId) -> Vec<HostPatch> {
        let painted = self.0.borrow();
        let mut later = painted.iter().skip_while(|it| it.host != Some(node));
        let Some(host) = later.next() else {
            return Vec::new();
        };
        let host = host.patch.visible;
        later
            .filter(|it| it.host.is_none())
            .map(|it| it.patch)
            .filter(|cover| {
                let common = cover.visible.intersect(&host);
                common.size.width > Pixels::ZERO && common.size.height > Pixels::ZERO
            })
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
