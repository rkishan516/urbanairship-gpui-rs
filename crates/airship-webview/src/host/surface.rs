//! The place of a web view among the elements of GPUI.
//!
//! A web view is a child window of the GPUI window. It covers what GPUI draws, and GPUI
//! neither moves nor clips it. So an element moves it to its own bounds, leaves of it what
//! GPUI would show of an element there, and hides it in a frame that does not paint it. Where
//! the scene or the window paints something over it, it gets a hole: the button in it shows and
//! takes the mouse. What lies behind the web view shows around the button, not the page. A
//! plain colour that lets the page through is no hole: the page shows it itself.

use std::{
    cell::{Cell, OnceCell, RefCell},
    panic::Location,
    rc::Rc,
    time::Duration,
};

use airship_gpui::scene_view::{HostPatch, HostPlace, HostShade};
use gpui::{
    App, BackgroundExecutor, Bounds, Corners, DispatchPhase, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, MouseDownEvent, Pixels, Point, Style, Window, relative,
};
use winsafe::{self as w, co, prelude::Handle};
use wry::{
    Rect, WebView, WebViewExtWindows,
    dpi::{LogicalPosition, LogicalSize},
};

use super::curtain::{Cloth, Curtain};
use crate::{
    guest::{self, Arrival, Keyboard},
    outline::{Area, Outline},
    shade::{self, Shade},
};

/// How often a web view looks whether its browser still runs.
const LOOK: Duration = Duration::from_secs(1);

/// A GPUI window and, inside it, the window of a web view.
pub(super) type Windows = (w::HWND, w::HWND);

/// A web view inside a GPUI window.
pub(crate) struct Web {
    view: WebView,
    windows: Option<Rc<Windows>>,
    placed: Cell<Option<Placement>>,
    /// `None` while all of it shows.
    outline: RefCell<Option<Outline>>,
    /// What its page shows above all else.
    shades: RefCell<Vec<Shade>>,
    /// Whether a shade lies over all of it.
    is_shaded: Cell<bool>,
    ignores_mouse: Cell<bool>,
    /// Lies over the parts that shades cover, from the first one on.
    curtain: OnceCell<Rc<Curtain>>,
    /// How many elements paint it.
    painted: Cell<usize>,
    /// What it loads when it shows for the first time.
    address: Cell<Option<String>>,
    keyboard: Cell<Keyboard>,
    on_painted: Box<dyn Fn(bool)>,
}

#[derive(Clone, Copy, PartialEq)]
struct Placement {
    bounds: Bounds<Pixels>,
    scale: f32,
}

impl Web {
    /// `parent` is the GPUI window that `view` is in. The page at `address` loads when the web
    /// view has its place, so that it never measures another size. `on_painted` hears when GPUI
    /// begins and when it stops painting the web view.
    pub(crate) fn new(
        view: WebView,
        parent: isize,
        address: Option<String>,
        on_painted: impl Fn(bool) + 'static,
    ) -> Rc<Self> {
        let windows = window_of_thread(w::GetCurrentThreadId(), parent).and_then(|top| {
            let child = child_of(&top, view.hwnd().0 as isize)?;
            Some(Rc::new((top, child)))
        });
        if windows.is_none() {
            tracing::warn!("the window of a web view was not found, so it is not clipped");
        }
        Rc::new(Self {
            view,
            windows,
            placed: Cell::new(None),
            outline: RefCell::default(),
            shades: RefCell::default(),
            is_shaded: Cell::new(false),
            ignores_mouse: Cell::new(false),
            curtain: OnceCell::new(),
            painted: Cell::new(0),
            address: Cell::new(address),
            keyboard: Cell::default(),
            on_painted: Box::new(on_painted),
        })
    }

    /// Returns when the browser behind the web view has ended, by itself or by force.
    pub(crate) async fn ended(self: Rc<Self>, executor: BackgroundExecutor) {
        // Nothing tells of it, but a web view without a browser refuses even an empty script.
        while self.view.evaluate_script("").is_ok() {
            executor.timer(LOOK).await;
        }
    }

    pub(crate) fn run(&self, script: &str) {
        if let Err(error) = self.view.evaluate_script(script) {
            tracing::warn!(%error, "a script did not run in a web view");
        }
    }

    /// Lets the mouse through to what GPUI draws at the same place.
    pub(crate) fn ignore_mouse(&self) {
        self.ignores_mouse.set(true);
        self.enable();
    }

    /// A window that is not enabled gets no mouse. The GPUI window under it does.
    fn enable(&self) {
        if let Some((_, child)) = self.windows.as_deref() {
            child.EnableWindow(!self.ignores_mouse.get() && !self.is_shaded.get());
        }
    }

    /// Lets nobody press the page while shades lie over all of it.
    fn set_shaded(&self, is_shaded: bool) {
        if self.is_shaded.replace(is_shaded) == is_shaded {
            return;
        }
        if is_shaded {
            self.release_keyboard();
        }
        self.enable();
    }

    fn show_shades(&self, shades: Vec<Shade>) {
        if *self.shades.borrow() != shades {
            self.run(&shade::script(&shades));
            *self.shades.borrow_mut() = shades;
        }
    }

    /// Another page is in the web view, which knows nothing of the shades.
    pub(crate) fn loaded(&self) {
        let shades = self.shades.borrow();
        if !shades.is_empty() {
            self.run(&shade::script(&shades));
        }
    }

    /// Puts it in front of the other web views of the window.
    pub(crate) fn raise(&self) {
        let Some((_, child)) = self.windows.as_deref() else {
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
        if let Some(curtain) = self.curtain.get() {
            curtain.adjust();
        }
    }

    /// Keeps the mouse from the part that `outline` shows.
    fn drape(&self, outline: Option<Outline>, window: &mut Window, cx: &mut App) {
        let (Some(windows), Some(placed)) = (&self.windows, self.placed.get()) else {
            return;
        };
        let place = Area::on_screen(placed.bounds, placed.scale);
        let room = windows.0.GetClientRect().unwrap_or_default();
        let cloth = outline.map(|outline| Cloth {
            room: w::SIZE {
                cx: room.right,
                cy: room.bottom,
            },
            outline: outline.moved(place.left, place.top),
        });
        if self.curtain.get().is_none() && cloth.is_some() {
            self.curtain
                .get_or_init(|| Curtain::new(windows.clone(), window, cx));
        }
        if let Some(curtain) = self.curtain.get() {
            curtain.hang(cloth);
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
    }

    /// Leaves of it what `outline` says.
    fn cut(&self, outline: Option<Outline>) {
        let Some((_, child)) = self.windows.as_deref() else {
            return;
        };
        if *self.outline.borrow() == outline {
            return;
        }
        let cut = match &outline {
            // Windows owns the region of a window.
            Some(outline) => {
                region_of(outline).and_then(|mut region| child.SetWindowRgn(&region.leak(), true))
            }
            None => child.SetWindowRgn(&w::HRGN::NULL, true),
        };
        match cut {
            Ok(()) => *self.outline.borrow_mut() = outline,
            Err(error) => tracing::warn!(%error, "a web view was not clipped"),
        }
    }

    fn show(&self, is_shown: bool) {
        if !is_shown {
            // Windows gives the keyboard of a window that hides to nobody.
            self.release_keyboard();
            if let Some(curtain) = self.curtain.get() {
                curtain.hang(None);
            }
        }
        if let Err(error) = self.view.set_visible(is_shown) {
            tracing::warn!(%error, is_shown, "a web view did not show or hide");
        }
        if is_shown
            && let Some(address) = self.address.take()
            && let Err(error) = self.view.load_url(&address)
        {
            tracing::warn!(%error, "a web view did not load its page");
        }
        (self.on_painted)(is_shown);
    }

    /// The point of the web view that is nearest to `point`, which counts from its top left
    /// corner, in the GPUI window.
    pub(crate) fn nearest(&self, point: Point<Pixels>) -> Option<Point<Pixels>> {
        let bounds = self.placed.get()?.bounds;
        let end = bounds.bottom_right();
        Some((bounds.origin + point).max(&bounds.origin).min(&end))
    }

    /// Whether the keyboard came to the page and has not left it.
    pub(crate) fn is_entered(&self) -> bool {
        self.keyboard.get().is_inside()
    }

    /// The element around the web view has focus.
    pub(crate) fn arrive(&self, forward: bool) {
        let arrival = self.with_keyboard(Keyboard::focused);
        if !self.has_keyboard()
            && let Err(error) = self.view.focus()
        {
            tracing::warn!(%error, "the keyboard did not come to a web view");
        }
        if arrival == Arrival::Enter {
            self.run(&guest::enter(forward));
        }
    }

    /// The user pressed the mouse in the page.
    pub(crate) fn pressed(&self) {
        self.with_keyboard(Keyboard::pressed);
    }

    /// The element around the web view lost focus.
    pub(crate) fn blurred(&self, is_window_active: bool) {
        if self.with_keyboard(|keyboard| keyboard.blurred(is_window_active)) {
            self.release_keyboard();
        }
    }

    /// Gives the keyboard back to the GPUI window, if this web view has it.
    pub(crate) fn release_keyboard(&self) {
        self.with_keyboard(Keyboard::left);
        if self.has_keyboard()
            && let Err(error) = self.view.focus_parent()
        {
            tracing::warn!(%error, "the keyboard did not leave a web view");
        }
    }

    fn has_keyboard(&self) -> bool {
        let Some((_, child)) = self.windows.as_deref() else {
            return false;
        };
        w::HWND::GetFocus().is_some_and(|focus| focus == *child || child.IsChild(&focus))
    }

    fn with_keyboard<T>(&self, act: impl FnOnce(&mut Keyboard) -> T) -> T {
        let mut keyboard = self.keyboard.get();
        let result = act(&mut keyboard);
        self.keyboard.set(keyboard);
        result
    }
}

/// Of rectangles, because `HRGN::CreateRoundRectRgn` of winsafe 0.0.29 mixes up its numbers and
/// gives an empty region.
pub(super) fn region_of(outline: &Outline) -> w::SysResult<w::guard::DeleteObjectGuard<w::HRGN>> {
    let region_of = |area: &Area| {
        w::HRGN::CreateRectRgn(w::RECT {
            left: area.left,
            top: area.top,
            right: area.right,
            bottom: area.bottom,
        })
    };
    let region = w::HRGN::CreateRectRgn(w::RECT::default())?;
    let shows = outline.shows.iter().map(|area| (area, co::RGN::OR));
    let holes = outline.holes.iter().map(|area| (area, co::RGN::DIFF));
    for (area, how) in shows.chain(holes) {
        region.CombineRgn(&region, &*region_of(area)?, how)?;
    }
    Ok(region)
}

pub(super) fn window_of_thread(thread: u32, raw: isize) -> Option<w::HWND> {
    let mut found = None;
    // Enumerating is the way to a handle that needs no unsafe code. It stops at the match.
    let _ = w::EnumThreadWindows(thread, |window: w::HWND| {
        if window.ptr() as isize == raw {
            found = Some(window);
        }
        found.is_none()
    });
    found
}

pub(super) fn child_of(top: &w::HWND, raw: isize) -> Option<w::HWND> {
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

/// What a web view leaves out.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Holes {
    /// All that is painted over it.
    Covers,
    /// Only what lies over its scene, and nothing of the scene.
    Layers,
}

/// Puts a web view where this element is.
pub(crate) struct Surface {
    web: Rc<Web>,
    name: &'static str,
    place: HostPlace,
    holes: Holes,
    shows_shades: bool,
}

/// `name` tells the surfaces of one view apart. `place` is the place in the scene that the web
/// view is in.
pub(crate) fn surface(
    web: &Rc<Web>,
    name: &'static str,
    place: &HostPlace,
    holes: Holes,
) -> Surface {
    Surface {
        web: web.clone(),
        name,
        place: place.clone(),
        holes,
        shows_shades: true,
    }
}

impl Surface {
    /// For a web view over another one, which shows the shades of both.
    pub(crate) fn without_shades(mut self) -> Self {
        self.shows_shades = false;
        self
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
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let visible = bounds.intersect(&window.content_mask().bounds);
        let scale = window.scale_factor();
        let (web, place, holes) = (self.web.clone(), self.place.clone(), self.holes);
        let shows_shades = self.shows_shades;
        // What covers the web view is painted after it.
        window.defer(cx, move |window, cx| {
            let (covers, shades) = match holes {
                Holes::Covers => (place.covers(), place.shades()),
                Holes::Layers => (place.layers(), place.layer_shades()),
            };
            // Something smaller than the place, such as a button in it, does not have its shape.
            let shape = place.shape().filter(|shape| shape.bounds == bounds);
            let patch = HostPatch {
                bounds,
                visible,
                corners: shape.map_or_else(Corners::default, |shape| shape.corners),
            };
            web.cut(Outline::of(&patch, &covers, scale));
            // Between solid covers a shade can lie over all the rest.
            let solid = covers.iter().map(|&patch| HostShade {
                patch,
                color: gpui::black(),
            });
            let over: Vec<_> = shades.iter().copied().chain(solid).collect();
            let is_shaded = !shades.is_empty() && shade::covers(&patch, &over);
            web.set_shaded(is_shaded);
            let shaded: Vec<_> = shades.iter().map(|shade| shade.patch).collect();
            let kept = Outline::shaded(&patch, &shaded, &covers, scale);
            web.drape(kept.filter(|_| !is_shaded), window, cx);
            if shows_shades {
                web.show_shades(Shade::of(&patch, &shades));
            }
        });
        let web = self.web.clone();
        window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
            // A click on what GPUI draws takes the keyboard, as it does from an element of GPUI.
            if phase == DispatchPhase::Capture {
                web.release_keyboard();
            }
        });
    }
}
