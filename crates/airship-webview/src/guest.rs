//! What a web view tells the window around it: that the user acts in it, that tab goes past its
//! end, and what is left of a turn of the mouse wheel.
//!
//! A frame of the Web SDK is part of the page around it, so the browser does all this there. A
//! web view is a window of its own, so a script in each of its documents does it here.

use std::{
    collections::hash_map::RandomState,
    hash::BuildHasher,
    time::{Duration, Instant},
};

use serde::Deserialize;

use crate::script;

/// Marks what the script says, because a page can post messages too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestMark(String);

impl GuestMark {
    /// One that no page can guess.
    pub fn random() -> Self {
        let part = || RandomState::new().hash_one(0_u8);
        Self(format!("{:016x}{:016x}", part(), part()))
    }

    /// The script for every document of the web view, before any script of a page.
    pub fn script(&self) -> String {
        format!("({GUEST})({});", script::literal(&self.0.as_str().into()))
    }

    /// Reads what the script posted. `None` for what a page posted.
    pub fn read(&self, message: &str) -> Option<GuestEvent> {
        serde_json::from_str(message.strip_prefix(self.0.as_str())?).ok()
    }
}

/// What the script tells.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum GuestEvent {
    /// The user pressed a button of the mouse, which also gives the page the keyboard.
    Press,
    /// The user did something else that lets a page open a window.
    Gesture,
    /// Tab went past the last element, or shift-tab past the first one.
    Leave { forward: bool },
    /// The page cannot scroll that far. In pixels down and to the right, at a place in the web
    /// view.
    Wheel { dx: f32, dy: f32, x: f32, y: f32 },
}

/// The script that moves the keyboard to the first element of the page, or to the last one.
pub fn enter(forward: bool) -> String {
    format!("window.__airshipEnter && window.__airshipEnter({forward});")
}

/// How long after a gesture a page may open a window, as in Chromium.
const LASTS: Duration = Duration::from_secs(5);
/// How much later than the window that it opens a gesture may be told.
const LATE: Duration = Duration::from_millis(500);

/// Lets a page open a window for a gesture of the user only, and one for each. The Web SDK leaves
/// this to the browser, but a web view asks for every window.
#[derive(Debug, Clone, Default)]
pub struct Gestures {
    felt: Option<Instant>,
    waiting: Option<(String, Instant)>,
}

impl Gestures {
    /// The user acted in the page. Gives the address that waited for that.
    pub fn felt(&mut self, now: Instant) -> Option<String> {
        let waiting = self.waiting.take();
        let address = waiting
            .filter(|(_, since)| now.duration_since(*since) <= LATE)
            .map(|(address, _)| address);
        self.felt = address.is_none().then_some(now);
        address
    }

    /// The page wants a window for `address`. Gives it back if it may open now.
    pub fn opened(&mut self, address: String, now: Instant) -> Option<String> {
        let felt = self.felt.take();
        if felt.is_some_and(|felt| now.duration_since(felt) <= LASTS) {
            return Some(address);
        }
        self.waiting = Some((address, now));
        None
    }
}

/// Whether a web view is to have the keyboard. GPUI knows only that the element around it has
/// focus.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keyboard {
    is_inside: bool,
}

/// What to do for the element that has focus now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrival {
    /// Give the page the keyboard, and focus to its first or last element.
    Enter,
    /// Give the page the keyboard back. What had focus in it still has.
    Return,
}

impl Keyboard {
    /// The element got focus, by the keyboard or because the window is the active one again.
    pub fn focused(&mut self) -> Arrival {
        if self.is_inside {
            return Arrival::Return;
        }
        self.is_inside = true;
        Arrival::Enter
    }

    /// The user pressed the mouse in the page, so the browser has moved the keyboard.
    pub fn pressed(&mut self) {
        self.is_inside = true;
    }

    /// The element lost focus. Whether the page must give the keyboard back, which it need not
    /// while the whole window has lost it.
    pub fn blurred(&mut self, is_window_active: bool) -> bool {
        is_window_active && self.left()
    }

    /// The keyboard is to leave the page. Whether it was there.
    pub fn left(&mut self) -> bool {
        std::mem::take(&mut self.is_inside)
    }
}

const GUEST: &str = r##"function (mark) {
  "use strict";
  var outer = window.parent;
  var isTop = outer === window;
  var webview = isTop && window.chrome && window.chrome.webview;
  if (isTop && !webview) {
    return;
  }
  // A page can replace all of these later.
  var post = isTop ? webview.postMessage.bind(webview) : outer.postMessage.bind(outer);
  var text = JSON.stringify;
  var later = window.setTimeout.bind(window);
  var styleOf = window.getComputedStyle.bind(window);
  var apply = Reflect.apply;
  var dataOf = Object.getOwnPropertyDescriptor(MessageEvent.prototype, "data").get;
  var tell = function (said) {
    if (isTop) {
      post(mark + text(said));
    } else {
      post({ airship: mark, said: said }, "*");
    }
  };

  // Tab. An element at each end of the page notices that the keyboard is about to leave.
  var edges = [];
  var forward;
  var fence = function () {
    var root = document.documentElement;
    if (!isTop || !root || !document.body) {
      return;
    }
    for (var i = edges.length; i < 2; i += 1) {
      var edge = document.createElement("airship-edge");
      edge.tabIndex = 0;
      edge.setAttribute("aria-hidden", "true");
      edge.style.cssText = "all: initial !important; display: block !important; " +
        "position: fixed !important; top: 0 !important; left: 0 !important; " +
        "width: 0 !important; height: 0 !important; outline: none !important;";
      edges.push(edge);
    }
    if (root.firstChild !== edges[0]) {
      root.insertBefore(edges[0], root.firstChild);
    }
    if (root.lastChild !== edges[1]) {
      root.appendChild(edges[1]);
    }
  };
  var isStop = function (it) {
    var isPlayer = (it.localName === "video" || it.localName === "audio") && it.controls;
    if (!(it.tabIndex >= 0 || (isPlayer && !it.hasAttribute("tabindex"))) || edges.includes(it)) {
      return false;
    }
    return !it.matches(":disabled") && !it.closest("[inert]") &&
      it.checkVisibility({ visibilityProperty: true });
  };
  // In the order of tab, which begins with the elements that have a number.
  var stops = function () {
    var numbered = [], others = [];
    var walk = function (root) {
      root.querySelectorAll("*").forEach(function (it) {
        if (isStop(it)) {
          (it.tabIndex > 0 ? numbered : others).push(it);
        }
        if (it.shadowRoot) {
          walk(it.shadowRoot);
        }
      });
    };
    walk(document);
    numbered.sort(function (a, b) { return a.tabIndex - b.tabIndex; });
    return { numbered: numbered, others: others, all: numbered.concat(others) };
  };
  var focus = function (it, isForward) {
    it.focus({ focusVisible: true });
    if (it.localName === "iframe" && it.contentWindow) {
      it.contentWindow.postMessage({ airship: mark, enter: isForward }, "*");
    }
  };
  var enter = function (isForward) {
    fence();
    var all = stops().all;
    var it = isForward ? all[0] : all[all.length - 1];
    if (it) {
      focus(it, isForward);
    } else if (document.activeElement) {
      document.activeElement.blur();
    }
  };
  var reached = function (edge, from) {
    var isEnd = edge === edges[1];
    var isForward = forward === undefined ? isEnd : forward;
    var there = stops();
    var next;
    if (isForward && !isEnd) {
      next = there.others[0];
    } else if (!isForward && isEnd && !from) {
      next = there.all[there.all.length - 1];
    } else if (!isForward && !isEnd && from && from.tabIndex === 0) {
      next = there.numbered[there.numbered.length - 1];
    }
    if (next) {
      focus(next, isForward);
    } else {
      edge.blur();
      tell({ kind: "leave", forward: isForward });
    }
  };
  ["focus", "focusin", "blur", "focusout"].forEach(function (type) {
    window.addEventListener(type, function (event) {
      if (edges.includes(event.target)) {
        event.stopImmediatePropagation();
        if (type === "focus") {
          reached(event.target, event.relatedTarget);
        }
      }
    }, true);
  });

  // What lets a page open a window.
  window.addEventListener("keydown", function (event) {
    if (!event.isTrusted) {
      return;
    }
    if (event.key === "Tab") {
      fence();
      forward = !event.shiftKey;
      later(function () { forward = undefined; }, 0);
    }
    if (event.key !== "Escape" && !event.repeat) {
      tell({ kind: "gesture" });
    }
  }, true);
  [["mousedown", "press"], ["pointerup", "gesture"]].forEach(function (pair) {
    window.addEventListener(pair[0], function (event) {
      if (event.isTrusted) {
        fence();
        tell({ kind: pair[1] });
      }
    }, true);
  });

  // The wheel.
  var kept = -Infinity;
  var isLeft = function (by, at, shown, whole) {
    return by < 0 ? at > 0 : by > 0 && at + shown + 1 < whole;
  };
  var scrolls = function (it, dx, dy) {
    var page = document.scrollingElement;
    var style = styleOf(it);
    var clips = ["hidden", "clip"];
    if (it === page || it === document.body) {
      var root = styleOf(document.documentElement);
      var isOfPage = root.overflowY === "visible" && root.overflowX === "visible";
      if (it === page) {
        style = isOfPage && document.body ? styleOf(document.body) : root;
      } else if (isOfPage) {
        return false;
      }
    } else {
      clips.push("visible");
    }
    var isX = !clips.includes(style.overflowX), isY = !clips.includes(style.overflowY);
    return (isX && isLeft(dx, it.scrollLeft, it.clientWidth, it.scrollWidth)) ||
      (isY && isLeft(dy, it.scrollTop, it.clientHeight, it.scrollHeight)) ||
      (isX && dx !== 0 && style.overscrollBehaviorX !== "auto") ||
      (isY && dy !== 0 && style.overscrollBehaviorY !== "auto");
  };
  // Whether something in `path` scrolls. The rest of one long turn stays where it began, as in
  // Chromium.
  var keeps = function (path, turn, now) {
    var isKept = now - kept < 500 || path.some(function (it) {
      return it instanceof Element && scrolls(it, turn.dx, turn.dy);
    });
    if (isKept) {
      kept = now;
    }
    return isKept;
  };
  window.addEventListener("wheel", function (event) {
    if (!event.isTrusted || event.ctrlKey) {
      return;
    }
    var unit = [1, 40, window.innerHeight][event.deltaMode];
    var turn = {
      kind: "wheel",
      dx: event.deltaX * unit, dy: event.deltaY * unit, x: event.clientX, y: event.clientY,
    };
    if (!keeps(event.composedPath(), turn, performance.now())) {
      // Only after all listeners of the page is it known whether one of them used the turn.
      later(function () {
        if (!event.defaultPrevented) {
          tell(turn);
        }
      }, 0);
    }
  }, { capture: true, passive: true });

  // What the script says in a frame of the page.
  window.addEventListener("message", function (event) {
    var data = apply(dataOf, event, []);
    if (!data || data.airship !== mark) {
      return;
    }
    event.stopImmediatePropagation();
    if (!data.said) {
      enter(data.enter);
      return;
    }
    var said = data.said;
    if (said.kind === "wheel") {
      var frame = Array.from(document.querySelectorAll("iframe, frame")).find(function (it) {
        return it.contentWindow === event.source;
      });
      var path = [document.scrollingElement];
      if (frame) {
        var place = frame.getBoundingClientRect();
        said.x += place.left + frame.clientLeft;
        said.y += place.top + frame.clientTop;
        for (path = []; frame; frame = frame.parentElement) {
          path.push(frame);
        }
      }
      if (keeps(path, said, performance.now())) {
        return;
      }
    } else {
      fence();
    }
    tell(said);
  }, true);

  if (isTop) {
    Object.defineProperty(window, "__airshipEnter", { value: enter });
    // A frame of the Web SDK cannot close itself either.
    window.close = function () {};
  }
}"##;
