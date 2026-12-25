//! A window that shows nothing and takes the mouse from a part of a web view.
//!
//! Where a colour lets a page through, the page has to be there and cannot get a hole. But the
//! browser hears each press on its window, and lets the page act for the user before any script
//! could stop it. So a window of our own lies there above the web view, and hands to GPUI what
//! it hears.

use std::{
    cell::{Cell, OnceCell, RefCell},
    mem,
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

use futures::{
    StreamExt,
    channel::mpsc::{self, UnboundedSender},
};
use gpui::{
    App, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, NavigationDirection,
    PlatformInput, Point, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, Window, point, px,
};
use winsafe::{self as w, co, gui, msg, prelude::*};

use super::surface::{Windows, child_of, region_of, window_of_thread};
use crate::{
    mouse::{Clicks, Reach, Wheel, side_button},
    outline::Outline,
};

/// The part of a web view that the mouse is kept from.
#[derive(Clone, PartialEq)]
pub(crate) struct Cloth {
    /// The inside of the GPUI window, in pixels of the screen. The curtain is as large, so that
    /// it stays where it is while the web view moves: a turn of the wheel must not fall into a
    /// gap between two steps of it.
    pub(crate) room: w::SIZE,
    /// Counted from the corner of the GPUI window.
    pub(crate) outline: Outline,
}

pub(crate) struct Curtain {
    around: Rc<Windows>,
    /// `None` until its thread has made it.
    window: OnceCell<w::HWND>,
    maker: gui::WindowMain,
    wanted: RefCell<Option<Cloth>>,
    hung: RefCell<Option<Cloth>>,
}

/// What the thread of a curtain tells the one of GPUI.
enum Word {
    /// The thread `thread` has made the window `window`.
    Made { thread: u32, window: isize },
    /// In pixels from the corner of the GPUI window.
    Mouse {
        at: w::POINT,
        keys: co::MK,
        deed: Deed,
    },
}

#[derive(Clone, Copy)]
enum Deed {
    Move,
    Down {
        button: MouseButton,
        clicks: usize,
    },
    Up {
        button: MouseButton,
        clicks: usize,
    },
    /// By so many lines.
    Turn(Point<f32>),
}

impl Curtain {
    pub(crate) fn new(around: Rc<Windows>, window: &mut Window, cx: &mut App) -> Rc<Self> {
        let (words, mut heard) = mpsc::unbounded();
        let maker = window_that_tells(&words);
        let curtain = Rc::new(Self {
            around,
            window: OnceCell::new(),
            maker: maker.clone(),
            wanted: RefCell::default(),
            hung: RefCell::default(),
        });
        let runs = maker.clone();
        // Without unsafe code only the loop of `run_main` makes a window, and it takes a thread.
        let started = thread::Builder::new()
            .name("airship-curtain".into())
            .spawn(move || {
                if let Err(error) = runs.run_main(Some(co::SW::HIDE)) {
                    tracing::warn!(%error, "the mouse goes to a page under a faint layer");
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "the mouse goes to a page under a faint layer");
            return curtain;
        }
        let kept = Rc::downgrade(&curtain);
        window
            .spawn(cx, async move |cx| {
                while let Some(word) = heard.next().await {
                    match word {
                        Word::Made { thread, window } => {
                            let Some(curtain) =
                                kept.upgrade().filter(|_| cx.update(|_, _| ()).is_ok())
                            else {
                                maker.close();
                                return;
                            };
                            curtain.made(thread, window);
                        }
                        Word::Mouse { at, keys, deed } => {
                            let told = cx.update(|window, cx| {
                                let input = input_of(at, keys, deed, window.scale_factor());
                                if !is_at_rest(&input, window) {
                                    window.dispatch_event(input, cx);
                                }
                            });
                            if told.is_err() {
                                return;
                            }
                        }
                    }
                }
            })
            .detach();
        curtain
    }

    fn made(&self, thread: u32, window: isize) {
        let Some(window) = window_of_thread(thread, window) else {
            return;
        };
        window.set_style(co::WS::CHILD | co::WS::CLIPSIBLINGS);
        if let Err(error) = window.SetParent(&self.around.0) {
            tracing::warn!(%error, "the mouse goes to a page under a faint layer");
            self.maker.close();
            return;
        }
        // It is made once.
        let _ = self.window.set(window);
        self.adjust();
    }

    /// Lies over this part from now on.
    pub(crate) fn hang(&self, cloth: Option<Cloth>) {
        *self.wanted.borrow_mut() = cloth;
        self.adjust();
    }

    /// Follows its web view, which may have come in front of it.
    pub(crate) fn adjust(&self) {
        let Some(window) = self.window.get() else {
            return;
        };
        let wanted = self.wanted.borrow();
        let is_hung = *self.hung.borrow() == *wanted;
        let Some(cloth) = &*wanted else {
            if !is_hung {
                window.ShowWindow(co::SW::HIDE);
                *self.hung.borrow_mut() = None;
            }
            return;
        };
        let above = self.around.1.GetWindow(co::GW::HWNDPREV).ok();
        if is_hung && above.as_ref() == Some(window) {
            return;
        }
        let (order, keep) = match above {
            Some(above) if above == *window => (w::HwndPlace::None, co::SWP::NOZORDER),
            Some(above) => (w::HwndPlace::Hwnd(above), co::SWP::default()),
            None => (w::HwndPlace::Place(co::HWND_PLACE::TOP), co::SWP::default()),
        };
        let keep = keep | co::SWP::NOACTIVATE;
        let hung = window
            .SetWindowPos(order, w::POINT::default(), cloth.room, keep)
            .and_then(|()| region_of(&cloth.outline))
            // Windows owns the region of a window.
            .and_then(|mut region| window.SetWindowRgn(&region.leak(), false));
        match hung {
            Ok(()) => {
                // Not before it has its region, or it takes the mouse from the whole window.
                window.ShowWindow(co::SW::SHOWNA);
                *self.hung.borrow_mut() = Some(cloth.clone());
            }
            Err(error) => tracing::warn!(%error, "the mouse goes to a page under a faint layer"),
        }
    }
}

impl Drop for Curtain {
    fn drop(&mut self) {
        // It has gone already if the GPUI window has.
        if self.window.get().is_some_and(w::HWND::IsWindow) {
            self.maker.close();
        }
    }
}

/// A window that is not made yet. Its thread must never wait for the one of GPUI, which waits for
/// it when it moves the window.
///
/// What it leaves to Windows may go on to the GPUI window at once, and GPUI drops what comes while
/// it moves this one. So all that GPUI scrolls or presses by has to go through `words`.
fn window_that_tells(words: &UnboundedSender<Word>) -> gui::WindowMain {
    let window = gui::WindowMain::new(gui::WindowMainOpts {
        class_name: "AirshipCurtain",
        class_bg_brush: gui::Brush::None,
        // The GPUI window sets the cursor when its child leaves that to it.
        class_cursor: gui::Cursor::None,
        style: co::WS::POPUP,
        ex_style: co::WS_EX::NOPARENTNOTIFY,
        process_dlg_msgs: false,
        ..gui::WindowMainOpts::default()
    });
    let (own, says) = (window.clone(), words.clone());
    window.on().wm_create(move |_| {
        let made = Word::Made {
            thread: w::GetCurrentThreadId(),
            window: own.hwnd().ptr() as isize,
        };
        says.unbounded_send(made).ok();
        Ok(0)
    });

    let tell = {
        let (own, says) = (window.clone(), words.clone());
        move |at: w::POINT, keys: co::MK, deed: Deed| {
            if let Some(at) = in_parent(own.hwnd(), at) {
                says.unbounded_send(Word::Mouse { at, keys, deed }).ok();
            }
        }
    };
    let is_watched = Rc::new(Cell::new(false));
    window.on().wm_mouse_move({
        let (own, tell, is_watched) = (window.clone(), tell.clone(), is_watched.clone());
        move |it| {
            if !is_watched.get() {
                is_watched.set(watch(own.hwnd()));
            }
            tell(it.coords, it.vkey_code, Deed::Move);
            Ok(())
        }
    });
    window.on().wm_mouse_leave({
        let (own, tell) = (window.clone(), tell.clone());
        move || {
            is_watched.set(false);
            // What the mouse was over must hear that it is elsewhere now.
            let now = w::GetCursorPos().and_then(|at| own.hwnd().ScreenToClient(at));
            if let Ok(at) = now {
                tell(at, co::MK::default(), Deed::Move);
            }
            Ok(())
        }
    });
    for message in [co::WM::MOUSEWHEEL, co::WM::MOUSEHWHEEL] {
        let (own, says) = (window.clone(), words.clone());
        // winsafe mixes up the parts of `WM_MOUSEHWHEEL`.
        window.on().wm(message, move |it: msg::Wm| {
            let (keys, distance) = halves(it.wparam);
            let keys = held(keys);
            let turn = match message {
                co::WM::MOUSEWHEEL => wheel().turned(distance, keys.has(co::MK::SHIFT)),
                _ => wheel().turned_sideways(distance),
            };
            let (x, y) = halves(it.lparam as usize);
            let (x, y) = (x.into(), y.into());
            let top = own.hwnd().GetParent();
            if let Ok(at) = top.and_then(|it| it.ScreenToClient(w::POINT { x, y })) {
                let deed = Deed::Turn(turn);
                says.unbounded_send(Word::Mouse { at, keys, deed }).ok();
            }
            Ok(0)
        });
    }
    let clicks = Rc::new(RefCell::new(Clicks::default()));
    for (button, down, twice, up) in [
        (
            Some(MouseButton::Left),
            co::WM::LBUTTONDOWN,
            co::WM::LBUTTONDBLCLK,
            co::WM::LBUTTONUP,
        ),
        (
            Some(MouseButton::Right),
            co::WM::RBUTTONDOWN,
            co::WM::RBUTTONDBLCLK,
            co::WM::RBUTTONUP,
        ),
        (
            Some(MouseButton::Middle),
            co::WM::MBUTTONDOWN,
            co::WM::MBUTTONDBLCLK,
            co::WM::MBUTTONUP,
        ),
        // The message says which of the two at the side it is.
        (
            None,
            co::WM::XBUTTONDOWN,
            co::WM::XBUTTONDBLCLK,
            co::WM::XBUTTONUP,
        ),
    ] {
        for message in [down, twice, up] {
            let (own, tell, clicks) = (window.clone(), tell.clone(), clicks.clone());
            window.on().wm(message, move |it: msg::Wm| {
                let (keys, side) = halves(it.wparam);
                let keys = held(keys);
                let Some(button) = button.or_else(|| side_button(side)) else {
                    return Ok(0);
                };
                let (x, y) = halves(it.lparam as usize);
                let (x, y) = (x.into(), y.into());
                if message == up {
                    let clicks = clicks.borrow().count();
                    tell(w::POINT { x, y }, keys, Deed::Up { button, clicks });
                    if pressed(keys).is_none() {
                        drop(own.hwnd().SetCapture());
                    }
                } else {
                    // Until the button is up, the mouse is followed beyond the window.
                    mem::forget(own.hwnd().SetCapture());
                    let mut clicks = clicks.borrow_mut();
                    let clicks = clicks.pressed(button, point(x, y), Instant::now(), reach());
                    tell(w::POINT { x, y }, keys, Deed::Down { button, clicks });
                }
                Ok(0)
            });
        }
    }
    window
}

/// Asks for word when the mouse leaves `window`.
fn watch(window: &w::HWND) -> bool {
    let mut wish = w::TRACKMOUSEEVENT::default();
    wish.dwFlags = co::TME::LEAVE;
    let own = window.ptr() as isize;
    let found = window.GetParent().map(|top| child_of(&top, own));
    let Ok(Some(found)) = found else {
        return false;
    };
    wish.hwndTrack = found;
    w::TrackMouseEvent(&mut wish).is_ok()
}

/// The point `at` of `window` in the window around it.
fn in_parent(window: &w::HWND, at: w::POINT) -> Option<w::POINT> {
    // winsafe reads them without their sign, which they have while the mouse is followed.
    let at = w::POINT {
        x: at.x as i16 as i32,
        y: at.y as i16 as i32,
    };
    let screen = window.ClientToScreen(at).ok()?;
    window.GetParent().ok()?.ScreenToClient(screen).ok()
}

/// The low and the high 16 bits of what comes with a message.
fn halves(it: usize) -> (i16, i16) {
    (it as i16, (it >> 16) as i16)
}

/// The keys and buttons that are down when a message comes, without unsafe code.
fn held(keys: i16) -> co::MK {
    [
        co::MK::LBUTTON,
        co::MK::RBUTTON,
        co::MK::MBUTTON,
        co::MK::SHIFT,
        co::MK::CONTROL,
        co::MK::XBUTTON1,
        co::MK::XBUTTON2,
    ]
    .into_iter()
    .filter(|key| keys as u16 & key.raw() != 0)
    .fold(co::MK::default(), |all, key| all | key)
}

/// Read for each turn, since the user may change it.
fn wheel() -> Wheel {
    let kept = |name| {
        let place = Some("Control Panel\\Desktop");
        let value = w::HKEY::CURRENT_USER.RegGetValue(place, Some(name), co::RRF::RT_REG_SZ);
        match value {
            Ok(w::RegistryValue::Sz(text)) => Some(text),
            _ => None,
        }
    };
    let (lines, characters) = (kept("WheelScrollLines"), kept("WheelScrollChars"));
    Wheel::of(lines.as_deref(), characters.as_deref())
}

/// Read for each press, since the user may change it.
fn reach() -> Reach {
    Reach {
        time: Duration::from_millis(w::GetDoubleClickTime().into()),
        width: w::GetSystemMetrics(co::SM::CXDOUBLECLK),
        height: w::GetSystemMetrics(co::SM::CYDOUBLECLK),
    }
}

fn pressed(keys: co::MK) -> Option<MouseButton> {
    [
        (co::MK::LBUTTON, MouseButton::Left),
        (co::MK::RBUTTON, MouseButton::Right),
        (co::MK::MBUTTON, MouseButton::Middle),
        (
            co::MK::XBUTTON1,
            MouseButton::Navigate(NavigationDirection::Back),
        ),
        (
            co::MK::XBUTTON2,
            MouseButton::Navigate(NavigationDirection::Forward),
        ),
    ]
    .into_iter()
    .find_map(|(key, button)| keys.has(key).then_some(button))
}

/// GPUI leaves out such a move of its own window too: it would end the use of the keyboard.
fn is_at_rest(input: &PlatformInput, window: &Window) -> bool {
    matches!(input, PlatformInput::MouseMove(it)
        if it.pressed_button.is_none() && it.position == window.mouse_position())
}

fn input_of(at: w::POINT, keys: co::MK, deed: Deed, scale: f32) -> PlatformInput {
    let position = point(px(at.x as f32 / scale), px(at.y as f32 / scale));
    let modifiers = Modifiers {
        control: keys.has(co::MK::CONTROL),
        shift: keys.has(co::MK::SHIFT),
        alt: w::GetAsyncKeyState(co::VK::MENU),
        platform: w::GetAsyncKeyState(co::VK::LWIN) || w::GetAsyncKeyState(co::VK::RWIN),
        function: false,
    };
    match deed {
        Deed::Move => PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: pressed(keys),
            modifiers,
        }),
        Deed::Down { button, clicks } => PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count: clicks,
            first_mouse: false,
        }),
        Deed::Up { button, clicks } => PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            modifiers,
            click_count: clicks,
        }),
        Deed::Turn(lines) => PlatformInput::Scroll(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(lines),
            modifiers,
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        }),
    }
}
