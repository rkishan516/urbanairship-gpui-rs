//! The place of a web view among the elements of GPUI.
//!
//! A web view is a child window of the GPUI window. It covers what GPUI draws, and GPUI
//! neither moves nor clips it. So an element moves it to its own bounds, leaves of it what
//! GPUI would show of an element there, and hides it in a frame that does not paint it.

use std::{cell::Cell, panic::Location, rc::Rc};

use gpui::{
    App, Bounds, DispatchPhase, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    MouseDownEvent, Pixels, Style, Window, relative,
};
use winsafe::{self as w, co, prelude::Handle};
use wry::{
    Rect, WebView, WebViewExtWindows,
    dpi::{LogicalPosition, LogicalSize},
};

/// A web view inside a GPUI window.
pub(crate) struct Web {
    view: WebView,
    /// The GPUI window and, inside it, the window of the web view.
    windows: Option<(w::HWND, w::HWND)>,
    placed: Cell<Option<Placement>>,
    is_cut: Cell<bool>,
    /// How many elements paint it.
    painted: Cell<usize>,
    on_painted: Box<dyn Fn(bool)>,
}

#[derive(Clone, Copy, PartialEq)]
struct Placement {
    bounds: Bounds<Pixels>,
    /// The part of `bounds` that GPUI would show.
    shown: Bounds<Pixels>,
    scale: f32,
}

impl Web {
    /// `parent` is the GPUI window that `view` is in. `on_painted` hears when GPUI begins and
    /// when it stops painting the web view.
    pub(crate) fn new(
        view: WebView,
        parent: isize,
        on_painted: impl Fn(bool) + 'static,
    ) -> Rc<Self> {
        let windows = window_of_thread(parent).and_then(|top| {
            let child = child_of(&top, view.hwnd().0 as isize)?;
            Some((top, child))
        });
        if windows.is_none() {
            tracing::warn!("the window of a web view was not found, so it is not clipped");
        }
        Rc::new(Self {
            view,
            windows,
            placed: Cell::new(None),
            is_cut: Cell::new(false),
            painted: Cell::new(0),
            on_painted: Box::new(on_painted),
        })
    }

    pub(crate) fn run(&self, script: &str) {
        if let Err(error) = self.view.evaluate_script(script) {
            tracing::warn!(%error, "a script did not run in a web view");
        }
    }

    /// The address of the page it shows.
    pub(crate) fn address(&self) -> Option<String> {
        self.view.url().ok()
    }

    /// Puts it in front of the other web views of the window.
    pub(crate) fn raise(&self) {
        let Some((_, child)) = &self.windows else {
            return;
        };
        let raised = child.SetWindowPos(
            w::HwndPlace::Place(co::HWND_PLACE::TOP),
            w::POINT::default(),
            w::SIZE::default(),
            co::SWP::NOMOVE | co::SWP::NOSIZE | co::SWP::NOACTIVATE,
        );
        if let Err(error) = raised {
            tracing::warn!(%error, "a web view did not come to the front");
        }
    }

    fn place(&self, placement: Placement) {
        if self.placed.replace(Some(placement)) == Some(placement) {
            return;
        }
        let Bounds { origin, size } = placement.bounds;
        let moved = self.view.set_bounds(Rect {
            position: LogicalPosition::new(f32::from(origin.x), f32::from(origin.y)).into(),
            size: LogicalSize::new(f32::from(size.width), f32::from(size.height)).into(),
        });
        if let Err(error) = moved {
            tracing::warn!(%error, "a web view did not move to its place");
        }
        self.cut(placement);
    }

    /// Only a rectangle: a window with a round region does not show its page at all.
    fn cut(&self, placement: Placement) {
        let Some((_, child)) = &self.windows else {
            return;
        };
        let Placement {
            bounds,
            shown,
            scale,
        } = placement;
        let is_cut = shown != bounds;
        if !is_cut && !self.is_cut.get() {
            return;
        }
        let cut = if is_cut {
            let edge = |at: Pixels, from: Pixels| (f32::from(at - from) * scale).round() as i32;
            let left = edge(shown.left(), bounds.left());
            let top = edge(shown.top(), bounds.top());
            let rect = w::RECT {
                left,
                top,
                right: edge(shown.right(), bounds.left()).max(left),
                bottom: edge(shown.bottom(), bounds.top()).max(top),
            };
            // Windows owns the region of a window.
            w::HRGN::CreateRectRgn(rect)
                .and_then(|mut region| child.SetWindowRgn(&region.leak(), true))
        } else {
            child.SetWindowRgn(&w::HRGN::NULL, true)
        };
        match cut {
            Ok(()) => self.is_cut.set(is_cut),
            Err(error) => tracing::warn!(%error, "a web view was not clipped"),
        }
    }

    fn show(&self, is_shown: bool) {
        if let Err(error) = self.view.set_visible(is_shown) {
            tracing::warn!(%error, is_shown, "a web view did not show or hide");
        }
        (self.on_painted)(is_shown);
    }

    /// A click on what GPUI draws takes the keyboard, as it does from an element of GPUI.
    fn release_keyboard(&self) {
        let Some((top, _)) = &self.windows else {
            return;
        };
        let is_inside = w::HWND::GetFocus().is_some_and(|focus| top.IsChild(&focus));
        if is_inside && let Err(error) = self.view.focus_parent() {
            tracing::warn!(%error, "the keyboard did not leave a web view");
        }
    }
}

fn window_of_thread(raw: isize) -> Option<w::HWND> {
    let mut found = None;
    // Enumerating is the way to a handle that needs no unsafe code. It stops at the match.
    let _ = w::EnumThreadWindows(w::GetCurrentThreadId(), |window: w::HWND| {
        if window.ptr() as isize == raw {
            found = Some(window);
        }
        found.is_none()
    });
    found
}

fn child_of(top: &w::HWND, raw: isize) -> Option<w::HWND> {
    let mut found = None;
    top.EnumChildWindows(|window: w::HWND| {
        if window.ptr() as isize == raw {
            found = Some(window);
        }
        found.is_none()
    });
    found
}

/// Is in the state of the element for as long as GPUI paints it.
struct Painted(Rc<Web>);

impl Painted {
    fn new(web: Rc<Web>) -> Self {
        let painted = web.painted.get() + 1;
        web.painted.set(painted);
        if painted == 1 {
            web.show(true);
        }
        Self(web)
    }
}

impl Drop for Painted {
    fn drop(&mut self) {
        let painted = self.0.painted.get().saturating_sub(1);
        self.0.painted.set(painted);
        if painted == 0 {
            self.0.show(false);
        }
    }
}

/// Puts a web view where this element is.
pub(crate) struct Surface {
    web: Rc<Web>,
    name: &'static str,
}

/// `name` tells the surfaces of one view apart.
pub(crate) fn surface(web: &Rc<Web>, name: &'static str) -> Surface {
    Surface {
        web: web.clone(),
        name,
    }
}

impl Element for Surface {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name(self.name.into()))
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
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        self.web.place(Placement {
            bounds,
            shown: bounds.intersect(&window.content_mask().bounds),
            scale: window.scale_factor(),
        });
        let Some(id) = id else {
            return;
        };
        // GPUI drops the state of an element after the first frame without it.
        window.with_element_state::<Painted, _>(id, |painted, _| {
            let painted = painted.unwrap_or_else(|| Painted::new(self.web.clone()));
            ((), painted)
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        let web = self.web.clone();
        window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
            if phase == DispatchPhase::Capture {
                web.release_keyboard();
            }
        });
    }
}
