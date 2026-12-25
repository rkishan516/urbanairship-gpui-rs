//! What a web view tells the window around it: that the user acts in it, that tab goes past its
//! end, and what is left of a turn of the mouse wheel.
//!
//! A frame of the Web SDK is part of the page around it, so the browser does all this there. A
//! web view is a window of its own, so a script in each of its documents does it here.
//!
//! The page shares its windows with the script and can replace nearly every function there. The
//! script runs first in each window, so it takes the functions that it needs before the page can
//! get at them. What it says in a frame still goes through the page. So nothing that it says
//! holds the secret: each message has a number made from its words and the secret.

use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::RandomState},
    hash::BuildHasher,
    time::{Duration, Instant, SystemTime},
};

use serde::Deserialize;

/// Tells what the script says from what a page posts.
#[derive(Debug)]
pub struct GuestMark {
    secret: [u64; 2],
    /// For each document, the count and the time of the last message that was read.
    heard: RefCell<HashMap<String, (u64, u64)>>,
}

impl GuestMark {
    /// One that no page can guess.
    pub fn random() -> Self {
        let part = || RandomState::new().hash_one(0_u8);
        Self {
            secret: [part(), part()],
            heard: RefCell::default(),
        }
    }

    /// The script for every document of the web view, before any script of a page.
    pub fn script(&self) -> String {
        let [first, second] = self.secret;
        format!("({GUEST})({first}n, {second}n);")
    }

    /// Reads what the script posted. `None` for what a page posted, and for a message that was
    /// read before or that somebody held back.
    pub fn read(&self, message: &str) -> Option<GuestEvent> {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        self.read_at(message, now.unwrap_or_default())
    }

    /// The same at another time, which counts from 1970.
    pub fn read_at(&self, message: &str, now: Duration) -> Option<GuestEvent> {
        let (seal, words) = message.split_once(' ')?;
        if u64::from_str_radix(seal, 16).ok()? != sip_hash(self.secret, &format!("h{words}")) {
            return None;
        }
        let mut words = words.splitn(4, ' ');
        let document = words.next()?;
        let count = words.next()?.parse::<u64>().ok()?;
        let said_at = words.next()?.parse::<u64>().ok()?;
        let is_fresh = |said_at| now.saturating_sub(Duration::from_millis(said_at)) <= LASTS;

        let mut heard = self.heard.borrow_mut();
        heard.retain(|_, (_, said_at)| is_fresh(*said_at));
        let last = heard.get(document).map_or(0, |(count, _)| *count);
        if count <= last || !is_fresh(said_at) {
            return None;
        }
        heard.insert(document.to_owned(), (count, said_at));
        serde_json::from_str(words.next()?).ok()
    }
}

/// SipHash-2-4, which nobody can compute without the secret.
fn sip_hash([first, second]: [u64; 2], text: &str) -> u64 {
    fn mix(v: &mut [u64; 4]) {
        v[0] = v[0].wrapping_add(v[1]);
        v[1] = v[1].rotate_left(13) ^ v[0];
        v[0] = v[0].rotate_left(32);
        v[2] = v[2].wrapping_add(v[3]);
        v[3] = v[3].rotate_left(16) ^ v[2];
        v[0] = v[0].wrapping_add(v[3]);
        v[3] = v[3].rotate_left(21) ^ v[0];
        v[2] = v[2].wrapping_add(v[1]);
        v[1] = v[1].rotate_left(17) ^ v[2];
        v[2] = v[2].rotate_left(32);
    }
    let mut v = [
        first ^ 0x736f_6d65_7073_6575,
        second ^ 0x646f_7261_6e64_6f6d,
        first ^ 0x6c79_6765_6e65_7261,
        second ^ 0x7465_6462_7974_6573,
    ];
    let mut take = |word: u64| {
        v[3] ^= word;
        mix(&mut v);
        mix(&mut v);
        v[0] ^= word;
    };
    let (words, rest) = text.as_bytes().as_chunks::<8>();
    for word in words {
        take(u64::from_le_bytes(*word));
    }
    let rest = rest.iter().rev();
    let rest = rest.fold(0, |word, byte| word << 8 | u64::from(*byte));
    take((text.len() as u64) << 56 | rest);
    v[2] ^= 0xff;
    for _ in 0..4 {
        mix(&mut v);
    }
    v[0] ^ v[1] ^ v[2] ^ v[3]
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

    pub fn is_inside(&self) -> bool {
        self.is_inside
    }

    /// The keyboard is to leave the page. Whether it was there.
    pub fn left(&mut self) -> bool {
        std::mem::take(&mut self.is_inside)
    }
}

const GUEST: &str = r##"function (first, second) {
  "use strict";
  var outer = window.parent;
  var isTop = outer === window;
  var webview = isTop && window.chrome && window.chrome.webview;
  if (isTop && !webview) {
    return;
  }
  // A page can replace all of these later.
  var post = isTop ? webview.postMessage.bind(webview) : outer.postMessage.bind(outer);
  var later = window.setTimeout.bind(window);
  var clock = performance.now.bind(performance);
  var today = Date.now;
  var styleOf = window.getComputedStyle.bind(window);
  var apply = Reflect.apply;
  var parse = JSON.parse;
  var big = BigInt;
  var codeAt = String.prototype.charCodeAt;
  var indexOf = String.prototype.indexOf;
  var slice = String.prototype.slice;
  var hex = BigInt.prototype.toString;
  var reader = function (kind, name) {
    var get = Object.getOwnPropertyDescriptor(kind.prototype, name).get;
    return function (event) { return apply(get, event, []); };
  };
  var dataOf = reader(MessageEvent, "data"), sourceOf = reader(MessageEvent, "source");
  var keyOf = reader(KeyboardEvent, "key"), isHeld = reader(KeyboardEvent, "repeat");
  var hasShift = reader(KeyboardEvent, "shiftKey"), hasControl = reader(MouseEvent, "ctrlKey");
  var xOf = reader(MouseEvent, "clientX"), yOf = reader(MouseEvent, "clientY");
  var acrossOf = reader(WheelEvent, "deltaX"), downOf = reader(WheelEvent, "deltaY");
  var unitOf = reader(WheelEvent, "deltaMode");

  // SipHash-2-4 of a text in ASCII. Any other text has none.
  var ALL = 0xffffffffffffffffn;
  var hash = function (text) {
    var a = first ^ 0x736f6d6570736575n, b = second ^ 0x646f72616e646f6dn;
    var c = first ^ 0x6c7967656e657261n, d = second ^ 0x7465646279746573n;
    var turn = function (it, by) { return ((it << by) | (it >> (64n - by))) & ALL; };
    var mix = function () {
      a = (a + b) & ALL; b = turn(b, 13n) ^ a; a = turn(a, 32n);
      c = (c + d) & ALL; d = turn(d, 16n) ^ c;
      a = (a + d) & ALL; d = turn(d, 21n) ^ a;
      c = (c + b) & ALL; b = turn(b, 17n) ^ c; c = turn(c, 32n);
    };
    var take = function (word) { d ^= word; mix(); mix(); a ^= word; };
    var word = 0n, length = text.length;
    for (var i = 0; i < length; i += 1) {
      var code = apply(codeAt, text, [i]);
      if (code > 127) {
        return undefined;
      }
      word |= big(code) << big(8 * (i % 8));
      if (i % 8 === 7) {
        take(word);
        word = 0n;
      }
    }
    take(word | (big(length % 256) << 56n));
    c ^= 0xffn;
    mix(); mix(); mix(); mix();
    return apply(hex, a ^ b ^ c ^ d, [16]);
  };

  // `said` is JSON that is put together by hand, because a page can change how the browser does
  // it. The first letter keeps what goes through the page from what the app reads.
  var send = function (id, said) {
    var words = id + " " + said;
    if (isTop) {
      post(hash("h" + words) + " " + words);
    } else {
      post({ airship: hash("f" + words) + " " + words }, "*");
    }
  };
  var name = apply(slice, "" + Math.random(), [2]) + "-" + today();
  var count = 0;
  var tell = function (said) {
    count += 1;
    send(name + " " + count + " " + today(), said);
  };
  var wheelOf = function (turn) {
    return '{"kind":"wheel","dx":' + (+turn.dx) + ',"dy":' + (+turn.dy) +
      ',"x":' + (+turn.x) + ',"y":' + (+turn.y) + "}";
  };
  var before = function (text) { return apply(slice, text, [0, apply(indexOf, text, [" "])]); };
  var after = function (text) { return apply(slice, text, [apply(indexOf, text, [" "]) + 1]); };

  // A page can move focus to an end of itself too, but the keyboard leaves for a tab of the user
  // only. The tab may be told later, by a frame.
  var LATE = 500;
  var tabbed = -Infinity;
  var asked = -Infinity, asksForward;
  var leave = function (isForward) {
    tabbed = asked = -Infinity;
    tell('{"kind":"leave","forward":' + (isForward ? "true" : "false") + "}");
  };
  var askToLeave = function (isForward) {
    if (clock() - tabbed <= LATE) {
      leave(isForward);
    } else {
      asked = clock();
      asksForward = isForward;
    }
  };
  var feltTab = function () {
    if (clock() - asked <= LATE) {
      leave(asksForward);
    } else {
      tabbed = clock();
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
      it.contentWindow.postMessage({ airshipEnter: isForward }, "*");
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
      askToLeave(isForward);
    }
  };
  ["focus", "focusin", "blur", "focusout"].forEach(function (type) {
    window.addEventListener(type, function (event) {
      if (edges.includes(event.target)) {
        event.stopImmediatePropagation();
        if (type === "focus" && event.isTrusted) {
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
    if (keyOf(event) === "Tab") {
      fence();
      forward = !hasShift(event);
      later(function () { forward = undefined; }, 0);
      if (isTop) {
        feltTab();
      } else {
        tell('{"kind":"tab"}');
      }
    }
    if (keyOf(event) !== "Escape" && !isHeld(event)) {
      tell('{"kind":"gesture"}');
    }
  }, true);
  [["mousedown", "press"], ["pointerup", "gesture"]].forEach(function (pair) {
    var said = '{"kind":"' + pair[1] + '"}';
    window.addEventListener(pair[0], function (event) {
      if (event.isTrusted) {
        fence();
        tell(said);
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
    if (!event.isTrusted || hasControl(event)) {
      return;
    }
    var unit = [1, 40, window.innerHeight][unitOf(event)];
    var turn = {
      dx: acrossOf(event) * unit, dy: downOf(event) * unit, x: xOf(event), y: yOf(event),
    };
    if (!keeps(event.composedPath(), turn, clock())) {
      // Only after all listeners of the page is it known whether one of them used the turn.
      later(function () {
        if (!event.defaultPrevented) {
          tell(wheelOf(turn));
        }
      }, 0);
    }
  }, { capture: true, passive: true });

  // A page can keep what goes through it, so a tab counts once and not for long, as `read_at`
  // has it for what the app reads.
  var LASTS = 5000;
  var tabs = Object.create(null);
  var isNew = function (id) {
    var frame = before(id), rest = after(id);
    var count = +before(rest);
    if (count <= (tabs[frame] || 0) || today() - after(rest) > LASTS) {
      return false;
    }
    tabs[frame] = count;
    return true;
  };

  // What the script says in a frame of the page.
  window.addEventListener("message", function (event) {
    var data = event.isTrusted && dataOf(event);
    if (!data) {
      return;
    }
    if (typeof data.airshipEnter === "boolean") {
      if (!isTop && sourceOf(event) === outer) {
        event.stopImmediatePropagation();
        enter(data.airshipEnter);
      }
      return;
    }
    var sealed = data.airship;
    if (typeof sealed !== "string" || hash("f" + after(sealed)) !== before(sealed)) {
      return;
    }
    event.stopImmediatePropagation();
    var rest = after(sealed);
    var id = "";
    for (var i = 0; i < 3; i += 1) {
      id += (i ? " " : "") + before(rest);
      rest = after(rest);
    }
    var said = parse(rest);
    if (said.kind === "wheel") {
      var frame = Array.from(document.querySelectorAll("iframe, frame")).find(function (it) {
        return it.contentWindow === sourceOf(event);
      });
      var path = [document.scrollingElement];
      if (frame) {
        var place = frame.getBoundingClientRect();
        said.x += +place.left + +frame.clientLeft;
        said.y += +place.top + +frame.clientTop;
        for (path = []; frame; frame = frame.parentElement) {
          path.push(frame);
        }
      }
      if (keeps(path, said, clock())) {
        return;
      }
      rest = wheelOf(said);
    } else {
      fence();
    }
    if (isTop && said.kind === "tab") {
      if (isNew(id)) {
        feltTab();
      }
    } else {
      send(id, rest);
    }
  }, true);

  if (isTop) {
    Object.defineProperty(window, "__airshipEnter", { value: enter });
    // A frame of the Web SDK cannot close itself either.
    window.close = function () {};
  }
}"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_is_the_published_one() {
        let secret = [0x0706_0504_0302_0100, 0x0f0e_0d0c_0b0a_0908];
        let text = (0..15).map(char::from).collect::<String>();

        assert_eq!(sip_hash(secret, &text), 0xa129_ca61_49be_45e5);
        assert_eq!(sip_hash(secret, ""), 0x726f_db47_dd0e_0e31);
    }
}
