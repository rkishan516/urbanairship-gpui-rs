//! What holds for every layout, whatever happens to it and in which order.

#![allow(clippy::unwrap_used)]

mod support;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use airship_layout::environment::Environment;
use airship_layout::model::{AirshipLayout, NodeId, View, ViewKind};
use airship_layout::scene::{
    AsyncViewError, InputVerdict, SceneEffect, SceneEvent, SceneState, Swipe,
};
use serde_json::{Value, json};
use support::form::{checkbox, form, radio, sms, submit, text, toggle};
use support::stage::{button, column, label, layout, reported, setter, with_state};

/// The same throws in every run.
struct Dice(u64);

impl Dice {
    fn throw(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % sides
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[self.throw(items.len())].clone()
    }
}

fn shown_views(scene: &SceneState, view: &View) -> Vec<(NodeId, ViewKind)> {
    let mut found = Vec::new();
    view.walk(&mut |it| {
        if scene.is_shown(it.id) {
            found.push((it.id, it.kind.clone()));
        }
    });
    let loaded: Vec<_> = found
        .iter()
        .filter(|(_, kind)| matches!(kind, ViewKind::AsyncViewController(_)))
        .filter_map(|(id, _)| scene.async_content(*id).cloned())
        .filter(|it| !found.iter().any(|(id, _)| *id == it.id))
        .collect();
    for content in loaded {
        found.extend(shown_views(scene, &content));
    }
    found
}

/// Something that a user could do to one of the views on screen.
fn act(scene: &SceneState, dice: &mut Dice) -> SceneEvent {
    let views = shown_views(scene, &scene.layout().view);
    let useful: Vec<_> = views
        .into_iter()
        .filter(|(id, kind)| {
            scene.is_tappable(*id)
                || matches!(
                    kind,
                    ViewKind::TextInput(_)
                        | ViewKind::Dropdown(_)
                        | ViewKind::Score(_)
                        | ViewKind::Pager(_)
                        | ViewKind::Grid(_)
                        | ViewKind::Media(_)
                )
        })
        .collect();
    if useful.is_empty() {
        return SceneEvent::Tick(Duration::from_millis(700));
    }
    let (node, kind) = dice.pick(&useful);
    let is_on = dice.throw(2) == 0;
    match kind {
        ViewKind::TextInput(it) if it.locales.len() > 1 && is_on => SceneEvent::SmsLocaleSelected {
            input: node,
            index: dice.throw(it.locales.len()),
        },
        ViewKind::TextInput(_) => SceneEvent::TextChanged {
            input: node,
            text: dice
                .pick(&["", " ", "ada@example.com", "5035550123"])
                .into(),
        },
        ViewKind::Dropdown(_) if is_on => SceneEvent::OptionCleared { dropdown: node },
        ViewKind::Dropdown(it) => SceneEvent::OptionSelected {
            dropdown: node,
            index: dice.throw(it.options.len().max(1)),
        },
        ViewKind::Score(_) => SceneEvent::ScoreSelected {
            input: node,
            score: f64::from(u32::try_from(dice.throw(11)).unwrap()),
        },
        ViewKind::Grid(_) => SceneEvent::GridResized {
            grid: node,
            width: dice.pick(&[200., 600., 1200.]),
        },
        ViewKind::Media(_) => match dice.throw(4) {
            0 => SceneEvent::MediaLoading(node),
            1 => SceneEvent::VideoPlayingChanged {
                media: node,
                is_playing: is_on,
            },
            _ => SceneEvent::MediaReady(node),
        },
        ViewKind::Pager(_) => match dice.throw(3) {
            0 => SceneEvent::PagerTapped {
                pager: node,
                x: dice.pick(&[0.1, 0.5, 0.9]),
                y: 0.5,
            },
            1 => SceneEvent::PagerHeld {
                pager: node,
                is_pressed: is_on,
            },
            _ => SceneEvent::PagerSwiped {
                pager: node,
                swipe: dice.pick(&[Swipe::Left, Swipe::Right, Swipe::Up, Swipe::Down]),
            },
        },
        _ => SceneEvent::Tapped(node),
    }
}

/// How the host answers what the scene asked for.
fn answer(effect: &SceneEffect, dice: &mut Dice) -> Option<SceneEvent> {
    match effect {
        SceneEffect::ValidateInput { request, .. } => Some(SceneEvent::InputValidated {
            request: *request,
            verdict: dice.pick(&[
                InputVerdict::Valid("checked".into()),
                InputVerdict::Invalid,
                InputVerdict::Unavailable,
            ]),
        }),
        SceneEffect::LoadAsyncView { controller, .. } => Some(match dice.throw(3) {
            0 => SceneEvent::AsyncViewLoaded {
                controller: *controller,
                content: setter("late", "came", json!(true)),
            },
            1 => SceneEvent::AsyncViewLoaded {
                controller: *controller,
                content: label("late", json!({})),
            },
            _ => SceneEvent::AsyncViewFailed {
                controller: *controller,
                error: AsyncViewError::Server { status: 503 },
            },
        }),
        SceneEffect::InferFromText { request, text, .. } => {
            assert!(!text.is_empty() && text == text.trim(), "not put as typed");
            Some(SceneEvent::TextInferred {
                request: *request,
                output: dice.pick(&[Some(json!("praise")), Some(json!(7)), None]),
            })
        }
        _ => None,
    }
}

struct Run {
    scene: SceneState,
    open: Vec<SceneEvent>,
    submitted: HashSet<String>,
    history: Vec<String>,
}

impl Run {
    fn send(&mut self, event: SceneEvent, dice: &mut Dice) {
        self.history.push(format!("{event:?}"));
        let effects = self.scene.apply(event);
        let history = || self.history.join("\n");
        assert!(effects.len() < 100, "too much at once:\n{}", history());
        let is_dismissed = effects
            .iter()
            .filter(|it| matches!(it, SceneEffect::Dismiss { .. }))
            .count();
        assert_eq!(is_dismissed, usize::from(!self.scene.is_open()));
        for effect in &effects {
            if let SceneEffect::Report { report, .. } = effect
                && report.event_type() == "in_app_form_result"
            {
                let form = reported(report)[1]["forms"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .next()
                    .cloned();
                assert!(
                    self.submitted.insert(form.unwrap()),
                    "a form is handed in twice:\n{}",
                    history()
                );
            }
            self.open.extend(answer(effect, dice));
        }
        // Nothing is left over that needed another event.
        if self.scene.is_open() && self.scene.next_deadline() != Some(Duration::ZERO) {
            let left = self.scene.clone().apply(SceneEvent::Tick(Duration::ZERO));
            assert_eq!(left, [], "left over:\n{}", history());
        }
    }

    /// Lets the clock run as the scene view does.
    fn wait(&mut self, dice: &mut Dice) {
        let mut standstill = 0;
        for _ in 0..5 {
            let Some(until) = self.scene.next_deadline() else {
                return;
            };
            self.send(SceneEvent::Tick(until), dice);
            standstill = if until.is_zero() { standstill + 1 } else { 0 };
            assert!(standstill < 5, "stands still:\n{}", self.history.join("\n"));
        }
    }
}

/// Everything that is timed or checked, on the pages of one story.
fn busy(mode: &str, branches: bool) -> Value {
    let ends = |outcome: Value, seconds: f64| json!([{ "identifier": "end", "delay": seconds, "outcomes": [outcome] }]);
    let next = json!({ "type": "pager_step_navigation", "direction": "next", "boundary_behavior": "wrap" });
    let page = |identifier: &str, view: Value, actions: Value| {
        json!({
            "identifier": identifier, "view": view, "automated_actions": actions,
            "branching": { "next_page": { "selectors": [
                {
                    "page_id": "form",
                    "when_state_matches": { "key": "came", "value": { "equals": true } },
                },
                { "page_id": if identifier == "form" { "late" } else { "end" } },
            ] } },
        })
    };
    let choices = json!({
        "type": "checkbox_controller", "identifier": "foods", "min_selection": 1,
        "max_selection": 2, "view": column(vec![checkbox("fish"), checkbox("rice")]),
    });
    let colors = json!({
        "type": "radio_input_controller", "identifier": "color", "required": true,
        "view": column(vec![radio("red"), radio("blue")]),
    });
    let child = json!({
        "type": "form_controller", "identifier": "child", "validation_mode": { "type": mode },
        "view": column(vec![
            text("street", "text", true),
            button("save", json!({ "button_click": ["form_submit", "pager_next"] })),
        ]),
    });
    let late = json!({
        "type": "async_view_controller", "identifier": "late view",
        "request": { "type": "content", "url": "https://example.com/view" },
        "retry_policy": { "max_retries": 2, "initial_backoff_seconds": 1, "max_backoff_seconds": 4 },
        "placeholder": column(vec![
            toggle("early", false),
            button("retry", json!({ "button_click": ["async_view_retry"] })),
        ]),
    });
    let brief = json!({ "type": "set", "key": "came", "value": true, "ttl_seconds": 3 });
    let pages = vec![
        page(
            "form",
            column(vec![
                text("mail", "email", true),
                sms(false),
                choices,
                colors,
                child,
                submit(),
            ]),
            ends(next.clone(), 8.),
        ),
        page(
            "late",
            column(vec![
                late,
                button("brief", json!({ "state_actions": [brief] })),
            ]),
            ends(next, 5.),
        ),
        page(
            "end",
            column(vec![
                button(
                    "again",
                    json!({ "button_click": ["form_validate", "pager_start"] }),
                ),
                submit(),
            ]),
            json!([]),
        ),
    ];
    let mut controller = json!({
        "type": "pager_controller", "identifier": "story",
        "view": { "type": "pager", "items": pages, "gestures": [{
            "type": "hold", "identifier": "hold",
            "press_behavior": { "behaviors": ["pager_pause"] },
            "release_behavior": { "behaviors": ["pager_resume"] },
        }] },
    });
    if branches {
        controller["branching"] = json!({ "pager_completions": [{
            "when_state_matches": { "key": "came", "value": { "equals": true } },
        }] });
    }
    with_state(form(mode, vec![controller]))
}

fn layouts() -> Vec<(String, AirshipLayout)> {
    let mut found = Vec::new();
    for (mode, branches) in [("immediate", false), ("on_demand", true)] {
        found.push((format!("busy {mode}"), layout(busy(mode, branches))));
    }
    for directory in ["messages", "scenes"] {
        for path in support::fixture_paths(directory) {
            let document = support::read(&path);
            for layout in [
                &document["display"]["layout"],
                &document["layout"],
                &document,
            ] {
                if let Ok(layout) = AirshipLayout::from_value(layout.clone()) {
                    found.push((path.display().to_string(), layout));
                    break;
                }
            }
        }
    }
    found
}

#[test]
fn a_scene_holds_together_whatever_happens() {
    let layouts = layouts();
    assert!(layouts.len() >= 16);
    for (name, layout) in layouts {
        let layout = Arc::new(layout);
        for seed in 0..10 {
            let mut dice = Dice(seed);
            let mut run = Run {
                scene: SceneState::new(layout.clone(), Environment::default(), "seed"),
                open: Vec::new(),
                submitted: HashSet::new(),
                history: vec![name.clone()],
            };
            run.send(SceneEvent::Displayed, &mut dice);
            for _ in 0..60 {
                if !run.scene.is_open() {
                    break;
                }
                match dice.throw(4) {
                    0 => run.wait(&mut dice),
                    1 if !run.open.is_empty() => {
                        let index = dice.throw(run.open.len());
                        let event = run.open.swap_remove(index);
                        run.send(event, &mut dice);
                    }
                    _ => {
                        let event = act(&run.scene, &mut dice);
                        run.send(event, &mut dice);
                    }
                }
            }
        }
    }
}

/// Gives every page in `view` a text input and puts every text input to a
/// model of the app.
fn read_by_a_model(view: &mut Value) {
    match view {
        Value::Object(members) => {
            let is = |kind: &str| members.get("type") == Some(&json!(kind));
            let (is_pager, is_text_input) = (is("pager"), is("text_input"));
            let pages = members.get_mut("items").and_then(Value::as_array_mut);
            for page in pages.into_iter().flatten().filter(|_| is_pager) {
                page["view"] = column(vec![page["view"].take(), text("note", "text", false)]);
            }
            if is_text_input {
                let asks = json!({ "prompt": "Sum it up.", "output_schema": { "type": "string" } });
                members.insert("ai_inference".into(), asks);
            }
            members.values_mut().for_each(read_by_a_model);
        }
        Value::Array(items) => items.iter_mut().for_each(read_by_a_model),
        _ => {}
    }
}

#[test]
fn a_scene_holds_together_while_a_model_of_the_app_comes_and_goes() {
    let sample = support::fixture("scenes/ai-inference-feedback-branching.json");
    let mut layouts = vec![AirshipLayout::from_value(sample).unwrap()];
    for (mode, branches) in [("immediate", false), ("on_demand", true)] {
        let mut view = busy(mode, branches);
        read_by_a_model(&mut view);
        layouts.push(layout(view));
    }
    for (index, layout) in layouts.into_iter().enumerate() {
        let layout = Arc::new(layout);
        let mut answers = 0;
        for seed in 0..20 {
            let mut dice = Dice(seed);
            let mut run = Run {
                scene: SceneState::new(layout.clone(), Environment::default(), "seed"),
                open: Vec::new(),
                submitted: HashSet::new(),
                history: vec![format!("layout {index}, seed {seed}")],
            };
            run.send(SceneEvent::Displayed, &mut dice);
            for _ in 0..80 {
                if !run.scene.is_open() {
                    break;
                }
                match dice.throw(6) {
                    0 => run.wait(&mut dice),
                    1 if !run.open.is_empty() => {
                        let index = dice.throw(run.open.len());
                        let event = run.open.swap_remove(index);
                        run.send(event, &mut dice);
                    }
                    2 => {
                        let is_available = dice.throw(4) != 0;
                        run.send(SceneEvent::TextInferenceChanged { is_available }, &mut dice);
                    }
                    _ => {
                        let event = act(&run.scene, &mut dice);
                        run.send(event, &mut dice);
                    }
                }
            }
            let is_answer = |event: &&String| event.starts_with("TextInferred");
            answers += run.history.iter().filter(is_answer).count();
        }
        assert!(answers > 10, "layout {index} hardly asked the model");
    }
}
