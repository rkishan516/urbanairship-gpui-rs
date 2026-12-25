//! The keyboard and the mouse, where a web view and what GPUI draws share them.

use std::{rc::Rc, time::Instant};

use gpui::{
    App, Context, FocusHandle, Keystroke, Modifiers, PlatformInput, ScrollDelta, ScrollEvent,
    Subscription, Window, point, px,
};
use winsafe::{GetAsyncKeyState, co};

use super::surface::Web;
use crate::guest::{Gestures, GuestEvent};

/// The web view as one more element that tab reaches.
pub(crate) struct Input {
    focus: FocusHandle,
    gestures: Gestures,
    _watch: [Subscription; 2],
}

impl Input {
    /// `web_of` finds the web view in the view that has this.
    pub(crate) fn new<V: 'static>(
        is_tab_stop: bool,
        web_of: fn(&V) -> Option<&Rc<Web>>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let focus = cx.focus_handle().tab_stop(is_tab_stop);
        let watch = [
            cx.on_focus(&focus, window, move |view, _, _| {
                if let Some(web) = web_of(view) {
                    web.arrive(!GetAsyncKeyState(co::VK::SHIFT));
                }
            }),
            cx.on_blur(&focus, window, move |view, window, _| {
                if let Some(web) = web_of(view) {
                    web.blurred(window.is_window_active());
                }
            }),
        ];
        Self {
            focus,
            gestures: Gestures::default(),
            _watch: watch,
        }
    }

    /// The element around the web view tracks it.
    pub(crate) fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    /// The web view shows from now on. Before that it cannot have the keyboard.
    pub(crate) fn shown(&self, web: &Web, window: &Window) {
        if self.focus.is_focused(window) {
            web.arrive(true);
        }
    }

    /// The page wants a window for `address`. Gives it back if it may open now.
    pub(crate) fn opened(&mut self, address: String) -> Option<String> {
        self.gestures.opened(address, Instant::now())
    }

    /// Gives the address of a window that may open now.
    pub(crate) fn hear(
        &mut self,
        event: GuestEvent,
        web: &Rc<Web>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        match event {
            GuestEvent::Press => {
                web.pressed();
                window.focus(&self.focus, cx);
                self.gestures.felt(Instant::now())
            }
            GuestEvent::Gesture => self.gestures.felt(Instant::now()),
            // The user may have gone elsewhere since.
            GuestEvent::Leave { .. } if !web.is_entered() => None,
            GuestEvent::Leave { forward } => {
                self.leave(forward, web.clone(), window, cx);
                None
            }
            GuestEvent::Wheel { dx, dy, x, y } => {
                let turn = ScrollEvent {
                    position: web.nearest(point(px(x), px(y)))?,
                    delta: ScrollDelta::Pixels(point(px(-dx), px(-dy))),
                    ..ScrollEvent::default()
                };
                // What it scrolls may be the scene, which is in use here.
                window.defer(cx, move |window, cx| {
                    window.dispatch_event(PlatformInput::Scroll(turn), cx);
                });
                None
            }
        }
    }

    /// Tab goes on in the scene, as if the page were one element of it.
    fn leave(&self, forward: bool, web: Rc<Web>, window: &mut Window, cx: &mut App) {
        web.release_keyboard();
        window.focus(&self.focus, cx);
        let focus = self.focus.clone();
        window.defer(cx, move |window, cx| {
            let tab = Keystroke {
                key: "tab".into(),
                modifiers: Modifiers {
                    shift: !forward,
                    ..Modifiers::default()
                },
                ..Keystroke::default()
            };
            window.dispatch_keystroke(tab, cx);
            // The page is all that tab reaches here, so it goes round in it.
            if focus.is_focused(window) {
                web.arrive(forward);
            }
        });
    }
}
