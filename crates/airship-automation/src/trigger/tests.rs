//! The compound sequences come from the Airship Android SDK (Apache-2.0).

use airship_core::seams::AppEvent;
use serde_json::{Value, json};

use super::*;

struct Counter {
    trigger: Trigger,
    progress: Progress,
}

impl Counter {
    fn new(trigger: Value) -> Self {
        Self {
            trigger: Trigger::parse(&trigger, Role::Execution).unwrap(),
            progress: Progress::default(),
        }
    }

    fn see(&mut self, event: TriggerEvent) -> bool {
        self.trigger.advance(&event, &mut self.progress)
    }

    fn app(&mut self, event: AppEvent) -> bool {
        let events = events_for(event);
        let fired = events.into_iter().filter(|event| self.see(event.clone()));
        fired.count() > 0
    }

    fn session(&mut self, id: &str) -> bool {
        self.see(TriggerEvent::State(SessionState {
            session_id: Some(id.into()),
            new_version: None,
        }))
    }

    /// The trigger's own count, then those of its children by id.
    fn counts(&self) -> (f64, Vec<f64>) {
        let children = self.progress.children.values();
        (self.progress.count, children.map(|c| c.count).collect())
    }

    /// `steps` pairs an event with the counts after it. The last one must fire, and no other.
    fn check(&mut self, steps: &[(AppEvent, f64, [f64; 2])]) {
        for (index, (event, count, children)) in steps.iter().enumerate() {
            let fired = self.app(event.clone());
            assert_eq!(fired, index + 1 == steps.len(), "step {index}");
            assert_eq!(self.counts(), (*count, children.to_vec()), "step {index}");
        }
    }
}

const F: AppEvent = AppEvent::Foreground;
const I: AppEvent = AppEvent::AppInit;
const B: AppEvent = AppEvent::Background;

fn screen(name: &str) -> AppEvent {
    AppEvent::ScreenView {
        name: Some(name.into()),
    }
}

fn custom_event(name: &str, value: Option<f64>) -> AppEvent {
    AppEvent::CustomEvent {
        name: name.into(),
        value,
        body: json!({"event_name": name, "event_value": value, "properties": {}}),
    }
}

/// A child whose id sorts foreground before app init.
fn child(event_type: &str, goal: u32, options: Value) -> Value {
    let id = if event_type == "foreground" { "a" } else { "b" };
    let mut child = json!({"trigger": {"id": id, "type": event_type, "goal": goal}});
    child
        .as_object_mut()
        .unwrap()
        .extend(options.as_object().unwrap().clone());
    child
}

#[test]
fn any_of_two() {
    let mut counter = Counter::new(json!({"type": "or", "goal": 2, "children": [
        child("foreground", 2, json!({"reset_on_increment": true})),
        child("app_init", 2, json!({})),
    ]}));
    counter.check(&[
        (F, 0.0, [1.0, 0.0]),
        (I, 0.0, [1.0, 1.0]),
        (I, 1.0, [0.0, 0.0]),
        (I, 1.0, [0.0, 1.0]),
        (F, 1.0, [1.0, 1.0]),
        (F, 0.0, [0.0, 1.0]),
    ]);
}

#[test]
fn all_of_two() {
    let mut counter = Counter::new(json!({"type": "and", "goal": 2, "children": [
        child("foreground", 1, json!({})),
        child("app_init", 1, json!({})),
    ]}));
    counter.check(&[
        (F, 0.0, [1.0, 0.0]),
        (B, 0.0, [1.0, 0.0]),
        (I, 1.0, [0.0, 0.0]),
        (I, 1.0, [0.0, 1.0]),
        (F, 0.0, [0.0, 0.0]),
    ]);
}

#[test]
fn chain_with_a_sticky_link() {
    let mut counter = Counter::new(json!({"type": "chain", "goal": 2, "children": [
        child("foreground", 2, json!({"is_sticky": true})),
        child("app_init", 2, json!({})),
    ]}));
    counter.check(&[
        (F, 0.0, [1.0, 0.0]),
        (I, 0.0, [1.0, 0.0]),
        (F, 0.0, [2.0, 0.0]),
        (I, 0.0, [2.0, 1.0]),
        (I, 1.0, [2.0, 0.0]),
        (I, 1.0, [2.0, 1.0]),
        (I, 0.0, [2.0, 0.0]),
    ]);
}

#[test]
fn chain_starts_over_without_sticky_links() {
    let mut counter = Counter::new(json!({"type": "chain", "goal": 2, "children": [
        child("foreground", 2, json!({})),
        child("app_init", 2, json!({})),
    ]}));
    counter.check(&[
        (F, 0.0, [1.0, 0.0]),
        (I, 0.0, [1.0, 0.0]),
        (F, 0.0, [2.0, 0.0]),
        (I, 0.0, [2.0, 1.0]),
        (I, 1.0, [0.0, 0.0]),
        (I, 1.0, [0.0, 0.0]),
        (F, 1.0, [1.0, 0.0]),
        (F, 1.0, [2.0, 0.0]),
        (I, 1.0, [2.0, 1.0]),
        (I, 0.0, [0.0, 0.0]),
    ]);
}

#[test]
fn chain_link_sees_a_session_that_already_runs() {
    let mut counter = Counter::new(json!({"type": "chain", "goal": 1, "children": [
        {"is_sticky": true, "trigger": {"type": "custom_event_value", "goal": 1}},
        {"trigger": {"type": "active_session", "goal": 1}},
    ]}));
    assert!(!counter.session("s"));
    assert!(counter.app(custom_event("bought", None)));
}

#[test]
fn compounds_nest() {
    let mut counter = Counter::new(json!({"type": "and", "goal": 1, "children": [
        {"trigger": {"type": "or", "goal": 1, "children": [
            {"trigger": {"type": "app_init", "goal": 1}},
            {"trigger": {"type": "foreground", "goal": 1}},
        ]}},
        {"trigger": {"type": "chain", "goal": 1, "children": [
            {"trigger": {"type": "screen", "goal": 1}},
            {"trigger": {"type": "background", "goal": 1}},
        ]}},
    ]}));
    assert!(!counter.app(F));
    assert!(!counter.app(screen("home")));
    assert!(!counter.app(I));
    assert!(counter.app(B));
    assert_eq!(counter.progress.count, 0.0);
}

#[test]
fn session_and_version_count_once_each() {
    let mut sessions = Counter::new(json!({"type": "active_session", "goal": 1}));
    assert!(sessions.session("one"));
    assert!(!sessions.session("one"));
    assert!(!sessions.app(F));
    assert!(sessions.session("two"));

    let version = |v: &str| {
        TriggerEvent::State(SessionState {
            session_id: None,
            new_version: Some(v.into()),
        })
    };
    let predicate = json!({"scope": ["version"], "value": {"version_matches": "[2.0,)"}});
    let mut versions = Counter::new(json!({"type": "version", "goal": 1, "predicate": predicate}));
    assert!(!versions.see(version("1.5")));
    assert!(versions.see(version("2.1")));
    assert!(!versions.see(version("2.1")));
}

#[test]
fn a_seeded_trigger_waits_for_the_next_session() {
    let mut counter = Counter::new(json!({"type": "or", "goal": 1, "children": [
        {"trigger": {"type": "active_session", "goal": 1}},
    ]}));
    counter.progress = counter.trigger.progress_from(&SessionState {
        session_id: Some("one".into()),
        new_version: None,
    });
    assert!(!counter.session("one"));
    assert!(counter.session("two"));
}

#[test]
fn custom_events_count_by_number_or_by_value() {
    let predicate = json!({"scope": ["event_name"], "value": {"equals": "bought"}});
    let mut by_count =
        Counter::new(json!({"type": "custom_event_count", "goal": 2, "predicate": predicate}));
    assert!(!by_count.app(custom_event("bought", Some(9.0))));
    assert!(!by_count.app(custom_event("sold", None)));
    assert!(by_count.app(custom_event("bought", None)));

    let mut by_value = Counter::new(json!({"type": "custom_event_value", "goal": 10}));
    assert!(!by_value.app(custom_event("bought", Some(9.5))));
    assert!(by_value.app(custom_event("bought", None)));
}

#[test]
fn screens_match_by_name() {
    let mut counter = Counter::new(
        json!({"type": "screen", "goal": 1, "predicate": {"value": {"equals": "home"}}}),
    );
    assert!(!counter.app(screen("cart")));
    assert!(counter.app(screen("home")));
}

#[test]
fn urls_match_by_pattern_and_predicate() {
    let mut counter = Counter::new(json!({
        "type": "url_match", "goal": 1, "path_groups": "/shop/:item",
        "predicate": {"and": [
            {"scope": ["path_groups"], "key": "item", "value": {"equals": "shoe"}},
            {"scope": ["search_params"], "key": "ref",
             "value": {"array_contains": {"value": {"equals": "mail"}}}},
        ]},
    }));
    let mut open = |url: &str| counter.see(url_event(&url.parse().unwrap()));
    assert!(!open("https://a.test/shop/hat?ref=mail"));
    assert!(!open("https://a.test/shoe?ref=mail"));
    assert!(!open("https://a.test/shop/shoe"));
    assert!(open("https://a.test/shop/shoe?ref=ad&ref=mail"));
}

#[test]
fn url_events_describe_every_part() {
    let url = "https://a.test:8080/x%20y?q=1&q=2#/top".parse().unwrap();
    assert_eq!(
        *url_event(&url).body(),
        json!({
            "source": "https://a.test:8080/x%20y?q=1&q=2#/top",
            "search_params": {"q": ["1", "2"]},
            "path_groups": {},
            "hash_groups": {},
            "hash": "#/top",
            "host": "a.test:8080",
            "hostname": "a.test",
            "origin": "https://a.test:8080",
            "pathname": "/x%20y",
            "port": "8080",
            "protocol": "https:",
            "search": "?q=1&q=2",
        })
    );
}

#[test]
fn unknown_types_never_match() {
    let mut counter = Counter::new(json!({"type": "eclipse", "goal": 1}));
    assert!(!counter.app(F));
    assert!(!counter.session("s"));
}

#[test]
fn a_trigger_without_id_keeps_its_progress_across_restarts() {
    let json = json!({"type": "foreground", "goal": 2});
    let id = |role| Trigger::parse(&json, role).unwrap().id;
    assert_eq!(id(Role::Execution), id(Role::Execution));
    assert_ne!(id(Role::Execution), id(Role::Cancellation));
}

#[test]
fn pruning_drops_only_children_that_are_gone() {
    let mut counter = Counter::new(json!({"type": "and", "goal": 1, "children": [
        child("foreground", 1, json!({})),
        child("app_init", 1, json!({})),
    ]}));
    counter.app(F);
    let kept = Trigger::parse(
        &json!({"type": "and", "goal": 1, "children": [child("foreground", 1, json!({}))]}),
        Role::Execution,
    );
    kept.unwrap().prune(&mut counter.progress);
    assert_eq!(counter.counts(), (0.0, vec![1.0]));
}
