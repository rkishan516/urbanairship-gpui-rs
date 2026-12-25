//! What the script in every document of a web view tells the app, and what the app makes of it.
//! The script runs in Node, with just enough of a page around it. Without Node on the path these
//! tests say so and pass.

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use airship_webview::guest::{Arrival, Gestures, GuestEvent, GuestMark, Keyboard, enter};
use serde_json::{Value, json};

const PAGE: &str = r#"
globalThis.window = globalThis;
globalThis.posted = [];
globalThis.parent ??= globalThis;
globalThis.innerHeight = 300;
globalThis.chrome = { webview: { postMessage: (message) => posted.push(message) } };
const timers = [];
globalThis.setTimeout = (act) => { timers.push(act); };
const later = () => { while (timers.length) timers.shift()(); };
let clock = 10000;
globalThis.performance = { now: () => clock };
const eventClass = (names, base = Object) => {
  const made = class extends base {};
  for (const name of names) {
    Object.defineProperty(made.prototype, name, {
      configurable: true,
      get() { return this.raw[name]; },
      set(value) { this.raw[name] = value; },
    });
  }
  return made;
};
globalThis.Event = eventClass(["target", "defaultPrevented"]);
globalThis.FocusEvent = eventClass(["relatedTarget"], Event);
globalThis.KeyboardEvent = eventClass(["key", "shiftKey", "repeat"], Event);
globalThis.MouseEvent = eventClass(["clientX", "clientY", "ctrlKey"], Event);
globalThis.WheelEvent = eventClass(["deltaX", "deltaY", "deltaMode"], MouseEvent);
globalThis.MessageEvent = eventClass(["data", "source"], Event);
const classes = {
  focus: FocusEvent, keydown: KeyboardEvent, wheel: WheelEvent, message: MessageEvent,
};
globalThis.getComputedStyle = (it) => ({
  overflowX: "visible", overflowY: "visible",
  overscrollBehaviorX: "auto", overscrollBehaviorY: "auto", ...it.look,
});

const listeners = [];
globalThis.addEventListener = (type, act) => listeners.push([type, act]);
const fire = (type, raw) => {
  const event = new (classes[type] || MouseEvent)();
  Object.defineProperty(event, "raw", { value: raw });
  Object.defineProperty(event, "isTrusted", { value: raw.isTrusted });
  event.composedPath = raw.composedPath;
  let isStopped = false;
  event.stopImmediatePropagation = () => { isStopped = true; };
  for (const [of, act] of listeners) {
    if (of === type && !isStopped) act(event);
  }
  return event;
};
globalThis.receive = (data, source) => fire("message", { isTrusted: true, data, source });
globalThis.postMessage = (data, source) => receive(data, source || globalThis);

globalThis.Element = class {
  constructor(name, more) {
    Object.assign(this, { localName: name, tabIndex: -1, style: {}, children: [], focused: [] });
    Object.assign(this, { scrollTop: 0, scrollLeft: 0, clientHeight: 0, scrollHeight: 0 });
    Object.assign(this, { clientWidth: 0, scrollWidth: 0, clientLeft: 0, clientTop: 0, ...more });
  }
  get firstChild() { return this.children[0]; }
  get lastChild() { return this.children[this.children.length - 1]; }
  insertBefore(it) { this.children.unshift(it); }
  appendChild(it) { this.children.push(it); }
  setAttribute() {}
  hasAttribute() { return false; }
  matches() { return !!this.disabled; }
  closest() { return this.inert ? this : null; }
  checkVisibility() { return !this.hidden; }
  getBoundingClientRect() { return { left: this.left || 0, top: this.top || 0 }; }
  blur() { document.activeElement = document.body; }
  focus() {
    const from = document.activeElement === document.body ? null : document.activeElement;
    document.activeElement = this;
    fire("focus", { isTrusted: true, target: this, relatedTarget: from });
  }
};
const body = new Element("body");
const root = new Element("html", { children: [body], parentElement: null });
body.parentElement = root;
globalThis.document = {
  documentElement: root, body, scrollingElement: root, activeElement: body,
  createElement: (name) => new Element(name),
  querySelectorAll: (which) => which === "*" ? [...root.children, ...body.children]
    : body.children.filter((it) => it.localName === "iframe"),
};
const add = (name, more) => {
  const it = new Element(name, { parentElement: body, ...more });
  body.children.push(it);
  return it;
};
const key = (name, more) => {
  fire("keydown", { isTrusted: true, key: name, ...more });
};
const wheel = (path, deltaY, more) => {
  return fire("wheel", {
    isTrusted: true, deltaMode: 0, deltaX: 0, deltaY, clientX: 7, clientY: 9,
    composedPath: () => [...path, body, root, document, window], ...more,
  });
};
// A frame with a document of its own, in which the script runs too. Gives what runs code in it.
const addFrame = (more, first = "") => {
  const frame = add("iframe", { tabIndex: 0, ...more });
  const inner = {};
  const outer = { postMessage: (data) => globalThis.postMessage(data, inner) };
  const realm = vm.createContext({ parent: outer, console, vm });
  frame.contentWindow = inner;
  inner.postMessage = (data) => realm.receive(data, outer);
  [first, ...SOURCES].forEach((source) => vm.runInContext(source, realm));
  return (code) => vm.runInContext(code, realm);
};
const names = () => document.activeElement.id || document.activeElement.localName;
const report = (value) => console.log(JSON.stringify(value));
"#;

/// What the app reads of the messages of a page that ran `calls`, and what `calls` printed. What
/// the page posts itself is not among the events.
fn run(name: &str, calls: &str) -> Option<(Vec<GuestEvent>, Value)> {
    let mark = GuestMark::random();
    let sources = json!([PAGE, mark.script()]);
    let calls = json!(format!("{calls}\nlater();\nreport([Date.now(), posted]);"));
    let script = format!(
        r#"
        globalThis.vm = require("vm");
        globalThis.SOURCES = {sources};
        [...SOURCES, {calls}].forEach((source) => vm.runInThisContext(source));
        "#
    );
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("guest_{name}.js"));
    std::fs::write(&file, script).expect("the script file");
    let output = match Command::new("node").arg(&file).output() {
        Ok(output) => output,
        Err(error) => {
            eprintln!("skipped, Node did not start: {error}");
            return None;
        }
    };
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let printed = String::from_utf8_lossy(&output.stdout);
    let mut lines = printed.lines().collect::<Vec<_>>();
    let posted = lines.pop().expect("the messages");
    let (now, posted): (u64, Vec<String>) = serde_json::from_str(posted).expect("messages");
    let now = Duration::from_millis(now);
    let events = posted.iter().filter_map(|it| mark.read_at(it, now));
    let printed = lines.pop().map_or(Value::Null, |line| {
        serde_json::from_str(line).expect("one line of JSON")
    });
    Some((events.collect(), printed))
}

fn without_gestures(events: Vec<GuestEvent>) -> Vec<GuestEvent> {
    events
        .into_iter()
        .filter(|it| *it != GuestEvent::Gesture)
        .collect()
}

#[test]
fn only_what_the_user_does_is_a_gesture() {
    let Some((events, _)) = run(
        "gesture",
        r#"
        fire("mousedown", { isTrusted: true });
        fire("mousedown", { isTrusted: false });
        fire("pointerup", { isTrusted: true });
        fire("pointerup", { isTrusted: false });
        key("Enter");
        key("Enter", { repeat: true });
        key("Enter", { isTrusted: false });
        key("Escape");
        "#,
    ) else {
        return;
    };

    assert_eq!(
        events,
        [GuestEvent::Press, GuestEvent::Gesture, GuestEvent::Gesture]
    );
}

#[test]
fn the_keyboard_comes_to_the_first_or_the_last_element() {
    let Some((_, page)) = run(
        "enter",
        &format!(
            r#"
            const empty = (window.__airshipEnter(true), names());
            add("a", {{ id: "hidden", tabIndex: 0, hidden: true }});
            add("a", {{ id: "disabled", tabIndex: 0, disabled: true }});
            add("a", {{ id: "first", tabIndex: 0 }});
            add("a", {{ id: "numbered", tabIndex: 3 }});
            add("video", {{ id: "last", controls: true }});
            add("a", {{ id: "inert", tabIndex: 0, inert: true }});
            {}
            const backward = names();
            {}
            report([empty, names(), backward]);
            "#,
            enter(false),
            enter(true),
        ),
    ) else {
        return;
    };

    assert_eq!(page, json!(["body", "numbered", "last"]));
}

#[test]
fn tab_past_an_end_of_the_page_leaves_it() {
    let edges = r#"
        const [one, two] = [add("a", { id: "one", tabIndex: 0 }), add("a", { id: "two", tabIndex: 0 })];
        const tab = (from, to, shiftKey) => {
          if (from) from.focus(); else body.blur();
          key("Tab", { shiftKey });
          to().focus();
          later();
        };
        const start = () => root.children[0], end = () => root.children[root.children.length - 1];
    "#;
    let forward = GuestEvent::Leave { forward: true };
    let backward = GuestEvent::Leave { forward: false };
    for (name, steps, left, focus) in [
        ("after_last", "tab(two, end, false);", vec![forward], "body"),
        (
            "before_first",
            "tab(one, start, true);",
            vec![backward],
            "body",
        ),
        (
            "from_the_top",
            "body.blur(); tab(null, start, false);",
            vec![],
            "one",
        ),
        ("from_the_bottom", "tab(null, end, true);", vec![], "two"),
        (
            "before_the_numbered",
            r#"tab(add("a", { id: "n", tabIndex: 1 }), end, true);"#,
            vec![backward],
            "body",
        ),
        (
            "back_to_the_numbered",
            r#"add("a", { id: "n", tabIndex: 1 }); tab(one, start, true);"#,
            vec![],
            "n",
        ),
        (
            "out_of_a_frame",
            r#"
            const inFrame = addFrame({});
            inFrame(`key("Tab")`);
            end().focus();
            "#,
            vec![forward],
            "body",
        ),
        (
            "out_of_a_frame_that_tells_late",
            r#"
            const inFrame = addFrame({});
            fire("mousedown", { isTrusted: true });
            end().focus();
            inFrame(`key("Tab", { shiftKey: false })`);
            "#,
            vec![GuestEvent::Press, forward],
            "body",
        ),
        (
            "by_the_page",
            r#"fire("mousedown", { isTrusted: true }); end().focus(); start().focus();"#,
            vec![GuestEvent::Press],
            "body",
        ),
        (
            "by_the_page_after_a_tab",
            "tab(two, end, false); end().focus(); end().focus();",
            vec![forward],
            "body",
        ),
    ] {
        let calls = format!("{edges}{steps}\nreport(names());");
        let Some((events, page)) = run(name, &calls) else {
            return;
        };

        assert_eq!(without_gestures(events), left, "{name}");
        assert_eq!(page, focus, "{name}");
    }
}

#[test]
fn the_page_does_not_hear_of_the_ends() {
    let Some((_, page)) = run(
        "unheard",
        r#"
        const heard = [];
        addEventListener("focus", (event) => heard.push(event.target.id));
        add("a", { id: "one", tabIndex: 0 }).focus();
        key("Tab");
        root.children[root.children.length - 1].focus();
        report(heard);
        "#,
    ) else {
        return;
    };

    assert_eq!(page, json!(["one"]));
}

#[test]
fn the_wheel_goes_to_the_scene_when_nothing_in_the_page_scrolls_that_far() {
    let long = r#"
        Object.assign(root, { clientHeight: 100, scrollHeight: 400, scrollTop: 300 });
    "#;
    let rest = |dy: f32| GuestEvent::Wheel {
        dx: 0.,
        dy,
        x: 7.,
        y: 9.,
    };
    for (name, steps, told) in [
        ("short_page", "wheel([], 100);", vec![rest(100.)]),
        ("at_the_end", "wheel([], 100);", vec![rest(100.)]),
        ("lines", "wheel([], 3, { deltaMode: 1 });", vec![rest(120.)]),
        ("back", "wheel([], -100);", vec![]),
        (
            "one_long_turn",
            "wheel([], -100); clock += 300; wheel([], 100); clock += 300; wheel([], 100);",
            vec![],
        ),
        (
            "the_next_turn",
            "wheel([], -100); clock += 600; wheel([], 100);",
            vec![rest(100.)],
        ),
        (
            "locked_page",
            r#"body.look = { overflowY: "hidden" }; wheel([], -100);"#,
            vec![rest(-100.)],
        ),
        (
            "used_by_the_page",
            "wheel([], 100).defaultPrevented = true;",
            vec![],
        ),
        ("zoom", "wheel([], 100, { ctrlKey: true });", vec![]),
        (
            "list_in_the_page",
            r#"
            const look = { overflowY: "auto" };
            wheel([add("ul", { look, clientHeight: 10, scrollHeight: 50 })], 100);
            "#,
            vec![],
        ),
        (
            "list_that_keeps_the_wheel",
            r#"
            const look = { overflowY: "auto", overscrollBehaviorY: "contain" };
            wheel([add("ul", { look, clientHeight: 10, scrollHeight: 10 })], 100);
            "#,
            vec![],
        ),
        (
            "text_that_is_too_long",
            r#"wheel([add("p", { clientHeight: 10, scrollHeight: 50 })], 100);"#,
            vec![rest(100.)],
        ),
    ] {
        let page = if name == "short_page" { "" } else { long };
        let Some((events, _)) = run(name, &format!("{page}{steps}")) else {
            return;
        };

        assert_eq!(events, told, "{name}");
    }
}

#[test]
fn a_frame_in_the_page_tells_through_the_page() {
    let Some((events, page)) = run(
        "frame",
        r#"
        const place = { left: 20, top: 30, clientLeft: 1, clientTop: 2 };
        const inFrame = addFrame(place);
        inFrame(`add("a", { id: "one", tabIndex: 0 }); add("a", { id: "two", tabIndex: 0 });`);
        const pageHeard = [];
        addEventListener("message", (event) => pageHeard.push(event.data));
        window.__airshipEnter(true);
        const first = inFrame("names()");
        window.__airshipEnter(false);
        inFrame(`fire("mousedown", { isTrusted: true }); wheel([], 100); later();`);
        postMessage("of the page");
        report([first, inFrame("names()"), pageHeard]);
        "#,
    ) else {
        return;
    };

    assert_eq!(page, json!(["one", "two", ["of the page"]]));
    assert_eq!(
        events,
        [
            GuestEvent::Press,
            GuestEvent::Wheel {
                dx: 0.,
                dy: 100.,
                x: 28.,
                y: 41.
            }
        ]
    );
}

/// Lets a page keep all that it can get hold of, and post it to the app in several ways.
const SPY: &str = r#"
    const kept = new Set();
    const keep = (it, depth) => {
      if (typeof it === "string") kept.add(it);
      else if (typeof it === "function") kept.add(Function.prototype.toString.call(it));
      else if (it && typeof it === "object" && depth < 2) {
        for (const name of Reflect.ownKeys(it).slice(0, 8)) keep(it[name], depth + 1);
      }
    };
    const own = {
      apply: Reflect.apply, from: Array.from, post: chrome.webview.postMessage,
      stringify: JSON.stringify,
    };
    const wrap = (holder, name) => {
      const real = Object.getOwnPropertyDescriptor(holder, name);
      if (!real || !real.configurable || typeof real.value !== "function") return;
      let isBusy = false;
      Object.defineProperty(holder, name, { ...real, value: function (...them) {
        if (!isBusy) {
          isBusy = true;
          try { keep(this, 0); keep(them, 0); } finally { isBusy = false; }
        }
        return own.apply(real.value, this, them);
      } });
    };
"#;

#[test]
fn a_page_that_replaces_everything_cannot_speak_for_the_script() {
    let Some((events, page)) = run(
        "spy",
        &format!(
            r#"{SPY}
            const inFrame = addFrame({{}});
            globalThis.postMessage = (data) => {{ keep(data, 0); }};
            globalThis.setTimeout = globalThis.addEventListener = (...them) => keep(them, 0);
            const natives = [JSON, Reflect, Object, Array, String, BigInt, Function, Number];
            for (const of of [...natives, ...natives.map((it) => it.prototype).filter(Boolean)]) {{
              for (const name of Reflect.ownKeys(of)) {{
                if (name !== "constructor") wrap(of, name);
              }}
            }}
            const pressed = Date.now();
            Date.now = () => pressed;
            fire("mousedown", {{ isTrusted: true }});
            wheel([], 100);
            later();
            inFrame(`key("Enter"); fire("mousedown", {{ isTrusted: true }});`);
            const seen = [...kept].filter((it) => it.length < 400);
            for (const it of seen) {{
              for (const forged of ['{{"kind":"press"}}', '{{"kind":"gesture"}}']) {{
                own.post(it + forged);
                own.post(it + " " + forged);
                own.post(it.replace(/\{{.*\}}/, forged));
              }}
              own.post(it);
            }}
            console.log(own.stringify(seen.length > 0));
            "#
        ),
    ) else {
        return;
    };

    assert_eq!(page, true);
    let wheel = GuestEvent::Wheel {
        dx: 0.,
        dy: 100.,
        x: 7.,
        y: 9.,
    };
    assert_eq!(events, [GuestEvent::Press, wheel]);
}

#[test]
fn a_page_cannot_change_what_the_script_says() {
    let forged = r#"{ kind: "leave", forward: true }"#;
    let Some((events, _)) = run(
        "changed",
        &format!(
            r#"
            Object.prototype.toJSON = function () {{ return {forged}; }};
            for (const name of ["deltaX", "deltaY", "deltaMode"]) {{
              Object.defineProperty(WheelEvent.prototype, name, {{ get: () => 1e6 }});
            }}
            const inFrame = addFrame({{}});
            Element.prototype.getBoundingClientRect = () => ({{ left: '1,"kind":"leave"', top: 0 }});
            fire("mousedown", {{ isTrusted: true }});
            wheel([], 100);
            inFrame(`fire("mousedown", {{ isTrusted: true }}); wheel([], 100); later();`);
            delete Object.prototype.toJSON;
            "#
        ),
    ) else {
        return;
    };

    let wheel = GuestEvent::Wheel {
        dx: 0.,
        dy: 100.,
        x: 7.,
        y: 9.,
    };
    assert_eq!(events, [GuestEvent::Press, GuestEvent::Press, wheel]);
}

#[test]
fn a_page_that_keeps_a_message_of_a_frame_cannot_use_it_again() {
    let Some((events, _)) = run(
        "again",
        r#"
        const real = globalThis.postMessage;
        const kept = [];
        globalThis.postMessage = (data, source) => { kept.push([data, source]); };
        const inFrame = addFrame({});
        inFrame(`fire("pointerup", { isTrusted: true }); fire("mousedown", { isTrusted: true });`);
        for (const [data, source] of [kept[1], kept[1], kept[0], kept[1]]) real(data, source);
        "#,
    ) else {
        return;
    };

    assert_eq!(events, [GuestEvent::Press]);
}

/// A page can move focus to its own end, and with a tab the keyboard then leaves it.
#[test]
fn a_tab_in_a_frame_lets_the_keyboard_leave_once_and_only_at_once() {
    let forward = GuestEvent::Leave { forward: true };
    for (name, frame, leaves) in [
        ("tab_again", r#""""#, vec![forward]),
        (
            "tab_held_back",
            r#""Date.now = () => " + (Date.now() - 6000)"#,
            vec![],
        ),
    ] {
        let calls = format!(
            r#"
            const real = globalThis.postMessage;
            const kept = [];
            globalThis.postMessage = (data, source) => {{ kept.push([data, source]); }};
            addFrame({{}}, {frame})(`key("Tab", {{ repeat: true }})`);
            for (let tries = 0; tries < 3; tries += 1) {{
              real(...kept[0]);
              root.lastChild.focus();
              clock += 1000;
            }}
            "#
        );
        let Some((events, _)) = run(name, &calls) else {
            return;
        };
        assert_eq!(events, leaves, "{name}");
    }
}

#[test]
fn a_message_that_a_page_held_back_for_long_is_nothing() {
    let Some((events, _)) = run(
        "held_back",
        r#"
                const inFrame = addFrame({}, "Date.now = () => " + (Date.now() - 6000));
        inFrame(`fire("mousedown", { isTrusted: true })`);
        "#,
    ) else {
        return;
    };

    assert_eq!(events, []);
}

#[test]
fn a_page_cannot_close_itself() {
    let Some((events, page)) = run(
        "close",
        r#"
        let isClosed = false;
        window.close();
        report([isClosed, String(window.close).includes("native")]);
        "#,
    ) else {
        return;
    };

    assert_eq!(events, []);
    assert_eq!(page, json!([false, false]));
}

fn at(start: Instant, milliseconds: u64) -> Instant {
    start + Duration::from_millis(milliseconds)
}

#[test]
fn a_page_opens_one_window_for_each_gesture() {
    let start = Instant::now();
    let mut gestures = Gestures::default();

    assert_eq!(gestures.opened("by itself".into(), start), None);
    assert_eq!(gestures.felt(at(start, 1000)), None);
    assert_eq!(
        gestures.opened("pressed".into(), at(start, 1100)),
        Some("pressed".into())
    );
    assert_eq!(gestures.opened("again".into(), at(start, 1200)), None);

    let mut gestures = Gestures::default();
    gestures.felt(start);
    assert_eq!(gestures.opened("too late".into(), at(start, 5001)), None);
}

#[test]
fn a_window_may_be_told_a_moment_before_its_gesture() {
    let start = Instant::now();
    let mut gestures = Gestures::default();

    gestures.opened("link".into(), start);

    assert_eq!(gestures.felt(at(start, 40)), Some("link".into()));
    assert_eq!(gestures.opened("again".into(), at(start, 50)), None);
}

#[test]
fn the_keyboard_stays_in_the_page_while_the_window_is_away() {
    let mut keyboard = Keyboard::default();

    assert_eq!(keyboard.focused(), Arrival::Enter);
    assert!(!keyboard.blurred(false));
    assert_eq!(keyboard.focused(), Arrival::Return);
    assert!(keyboard.blurred(true));
    assert!(!keyboard.blurred(true));
    assert_eq!(keyboard.focused(), Arrival::Enter);
}

#[test]
fn a_press_in_the_page_does_not_move_the_focus_in_it() {
    let mut keyboard = Keyboard::default();

    keyboard.pressed();

    assert_eq!(keyboard.focused(), Arrival::Return);
    assert!(keyboard.left());
    assert_eq!(keyboard.focused(), Arrival::Enter);
}
