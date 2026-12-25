//! What the script in every document of a web view tells the app, and what the app makes of it.
//! The script runs in Node, with just enough of a page around it. Without Node on the path these
//! tests say so and pass.

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use airship_webview::guest::{Arrival, Gestures, GuestEvent, GuestMark, Keyboard, enter};
use serde_json::Value;

const PAGE: &str = r#"
globalThis.window = globalThis;
globalThis.posted = [];
globalThis.parent = globalThis;
globalThis.innerHeight = 300;
globalThis.chrome = { webview: { postMessage: (message) => posted.push(message) } };
const timers = [];
globalThis.setTimeout = (act) => { timers.push(act); };
const later = () => { while (timers.length) timers.shift()(); };
let clock = 10000;
globalThis.performance = { now: () => clock };
globalThis.MessageEvent = class { get data() { return this.sent; } };
globalThis.getComputedStyle = (it) => ({
  overflowX: "visible", overflowY: "visible",
  overscrollBehaviorX: "auto", overscrollBehaviorY: "auto", ...it.look,
});

const listeners = [];
globalThis.addEventListener = (type, act) => listeners.push([type, act]);
const fire = (type, event) => {
  let isStopped = false;
  event.stopImmediatePropagation = () => { isStopped = true; };
  for (const [of, act] of listeners) {
    if (of === type && !isStopped) act(event);
  }
  return !isStopped;
};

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
    fire("focus", { target: this, relatedTarget: from });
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
  const event = {
    isTrusted: true, deltaMode: 0, deltaX: 0, deltaY, clientX: 7, clientY: 9,
    composedPath: () => [...path, body, root, document, window], ...more,
  };
  fire("wheel", event);
  return event;
};
const names = () => document.activeElement.id || document.activeElement.localName;
const report = (value) => console.log(JSON.stringify(value));
"#;

/// What the app reads of the messages of a page that ran `calls`, and what `calls` printed.
fn run(name: &str, calls: &str) -> Option<(Vec<GuestEvent>, Value)> {
    let mark = GuestMark::random();
    let script = format!(
        "{PAGE}\n{}\n{calls}\nlater();\nreport(posted);\n",
        mark.script()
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
    let posted: Vec<String> = serde_json::from_str(posted).expect("a list of messages");
    let events = posted.iter().map(|it| mark.read(it).expect("an event"));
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
fn a_page_cannot_speak_for_the_script() {
    let mark = GuestMark::random();

    assert_ne!(mark, GuestMark::random());
    assert_eq!(mark.read(r#"{"kind":"press"}"#), None);
    assert_eq!(
        GuestMark::random().read(&format!(r#"{mark:?}{{"kind":"press"}}"#)),
        None
    );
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

    assert_eq!(page, serde_json::json!(["body", "numbered", "last"]));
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
            r#"fire("mousedown", { isTrusted: true }); end().focus();"#,
            vec![GuestEvent::Press, forward],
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

    assert_eq!(page, serde_json::json!(["one"]));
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
        const sent = [];
        const inner = { postMessage: (message) => sent.push(message) };
        const frame = add("iframe", { tabIndex: 0, left: 20, top: 30, clientLeft: 1, clientTop: 2 });
        frame.contentWindow = inner;
        window.__airshipEnter(true);
        const mark = sent[0].airship;
        const pageHeard = [];
        addEventListener("message", (event) => pageHeard.push(event.sent));
        const message = (sent) => {
          const event = new MessageEvent();
          fire("message", Object.assign(event, { sent, source: inner }));
        };
        message({ airship: mark, said: { kind: "press" } });
        message({ airship: mark, said: { kind: "wheel", dx: 0, dy: 100, x: 5, y: 6 } });
        message({ airship: "guess", said: { kind: "press" } });
        report([sent[0].enter, pageHeard.length]);
        "#,
    ) else {
        return;
    };

    assert_eq!(page, serde_json::json!([true, 1]));
    assert_eq!(
        events,
        [
            GuestEvent::Press,
            GuestEvent::Wheel {
                dx: 0.,
                dy: 100.,
                x: 26.,
                y: 38.
            }
        ]
    );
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
    assert_eq!(page, serde_json::json!([false, false]));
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
