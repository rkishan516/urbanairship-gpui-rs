//! Which of the elements that lie over each other a press is for.
//!
//! GPUI gives a press to all elements under the pointer. A blocking hitbox would keep it from
//! those below, but also from the elements around, that follow drags and note presses.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gpui::{
    Bounds, ContentMask, CursorStyle, DispatchPhase, Edges, Hitbox, HitboxBehavior, MouseButton,
    MouseDownEvent, MouseUpEvent, Pixels, Point, Window, WindowId, point,
};

/// What is known of the presses in one window.
#[derive(Default)]
struct Presses {
    /// The layers of which one has taken the event that is under way.
    taken_in: Weak<()>,
    /// There as long as a release is the end of a drag, and a click for nothing.
    drag: Weak<()>,
    last: Option<Point<Pixels>>,
}

thread_local! {
    static PRESSES: RefCell<HashMap<WindowId, Presses>> = RefCell::default();
}

fn presses<R>(window: &Window, with: impl FnOnce(&mut Presses) -> R) -> R {
    let window = window.window_handle().window_id();
    PRESSES.with_borrow_mut(|all| with(all.entry(window).or_default()))
}

/// Whether the press or the click that is under way in `window` is for something that lies over
/// the element that asks, or for nothing at all. It is only known in the bubble phase.
#[doc(hidden)]
pub fn is_covered(window: &Window) -> bool {
    presses(window, |presses| {
        presses.taken_in.strong_count() > 0 || presses.drag.strong_count() > 0
    })
}

/// Until the caller drops what this returns, nothing takes a release in `window` for a click.
pub(crate) fn keep_clicks_from_all(window: &Window) -> Rc<()> {
    let drag = Rc::new(());
    presses(window, |presses| presses.drag = Rc::downgrade(&drag));
    drag
}

/// Elements over each other, of which the topmost under the pointer takes a press with the left
/// mouse button. Those around them still hear of it.
///
/// This holds for the controls of this crate, and for all that asks [`is_covered`].
#[doc(hidden)]
#[derive(Default)]
pub struct Layers {
    token: Rc<()>,
    has_lowest: bool,
}

impl Layers {
    /// The next layer, over those before. It leaves the presses in `open_edges` to them. With
    /// `resets_cursor` it hides their mouse cursors.
    pub fn layer(&mut self, open_edges: Edges<Pixels>, resets_cursor: bool) -> Layer {
        let is_lowest = !std::mem::replace(&mut self.has_lowest, true);
        Layer {
            open_edges,
            token: self.token.clone(),
            is_lowest,
            resets_cursor: resets_cursor && !is_lowest,
        }
    }
}

/// One of some [`Layers`]. The element that has it tells it where it is, before it prepaints and
/// paints what is in the layer.
#[doc(hidden)]
pub struct Layer {
    open_edges: Edges<Pixels>,
    token: Rc<()>,
    is_lowest: bool,
    resets_cursor: bool,
}

fn without(edges: Edges<Pixels>, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::from_corners(
        bounds.origin + point(edges.left, edges.top),
        bounds.bottom_right() - point(edges.right, edges.bottom),
    )
}

/// What a layer does with an event of the mouse. The listeners of a frame run from the last
/// painted to the first, so those in a layer run before the layer, and the layers below after it.
fn pass(token: &Rc<()>, is_lowest: bool, is_hit: bool, taken_in: &mut Weak<()>) {
    if is_lowest {
        if taken_in.ptr_eq(&Rc::downgrade(token)) {
            *taken_in = Weak::new();
        }
    } else if is_hit && taken_in.strong_count() == 0 {
        *taken_in = Rc::downgrade(token);
    }
}

impl Layer {
    /// What hides the mouse cursors below, if the layer does so.
    pub fn insert_hitbox(&self, bounds: Bounds<Pixels>, window: &mut Window) -> Option<Hitbox> {
        self.resets_cursor.then(|| {
            let area = without(self.open_edges, bounds);
            window.insert_hitbox(area, HitboxBehavior::Normal)
        })
    }

    /// Follows the presses of the frame that is painted now.
    pub fn listen(&self, bounds: Bounds<Pixels>, hitbox: Option<&Hitbox>, window: &mut Window) {
        if let Some(hitbox) = hitbox {
            window.set_cursor_style(CursorStyle::Arrow, hitbox);
        }
        let is_lowest = self.is_lowest;
        let bounds = without(self.open_edges, bounds);
        let area = ContentMask { bounds }
            .intersect(&window.content_mask())
            .bounds;
        let token = self.token.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _| {
            if event.button != MouseButton::Left {
                return;
            }
            presses(window, |presses| match phase {
                DispatchPhase::Capture => {
                    presses.taken_in = Weak::new();
                    presses.last = Some(event.position);
                }
                DispatchPhase::Bubble => {
                    let is_hit = area.contains(&event.position);
                    pass(&token, is_lowest, is_hit, &mut presses.taken_in);
                }
            });
        });
        let token = self.token.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, _| {
            if event.button != MouseButton::Left {
                return;
            }
            presses(window, |presses| match phase {
                DispatchPhase::Capture => presses.taken_in = Weak::new(),
                DispatchPhase::Bubble => {
                    // A click is only for what is under the press and under the release.
                    let was_hit = presses.last.is_some_and(|press| area.contains(&press));
                    let is_hit = was_hit || area.contains(&event.position);
                    pass(&token, is_lowest, is_hit, &mut presses.taken_in);
                }
            });
        });
    }
}
