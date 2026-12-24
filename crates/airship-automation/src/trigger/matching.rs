//! Counting. Follows the compound trigger rules of the Airship Android SDK (Apache-2.0).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    definition::{Child, Rule, Trigger, TriggerKind},
    event::{SessionState, TriggerEvent},
};

/// How far one trigger got.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Progress {
    pub count: f64,
    /// The state last seen, so that it is counted once.
    #[serde(default, skip_serializing_if = "is_default")]
    pub state: SessionState,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub children: BTreeMap<String, Progress>,
}

fn is_default(state: &SessionState) -> bool {
    *state == SessionState::default()
}

impl Trigger {
    /// Counts `event`. True when that reached the goal, after which the count starts over.
    pub fn advance(&self, event: &TriggerEvent, progress: &mut Progress) -> bool {
        let is_reached = self.observe(event, progress) == Some(true);
        if is_reached {
            progress.count = 0.0;
        }
        is_reached
    }

    /// Progress that already knows `state`, so only a later one counts.
    pub fn progress_from(&self, state: &SessionState) -> Progress {
        let children = match &self.kind {
            TriggerKind::Event { .. } => BTreeMap::new(),
            TriggerKind::Compound { children, .. } => children
                .iter()
                .map(|child| {
                    let progress = child.trigger.progress_from(state);
                    (child.trigger.id.clone(), progress)
                })
                .collect(),
        };
        Progress {
            count: 0.0,
            state: state.clone(),
            children,
        }
    }

    /// Forgets children that a new definition no longer has.
    pub fn prune(&self, progress: &mut Progress) {
        let TriggerKind::Compound { children, .. } = &self.kind else {
            progress.children.clear();
            return;
        };
        progress
            .children
            .retain(|id, _| children.iter().any(|child| child.trigger.id == *id));
        for child in children {
            if let Some(progress) = progress.children.get_mut(&child.trigger.id) {
                child.trigger.prune(progress);
            }
        }
    }

    /// `None` when the event says nothing to this trigger.
    fn observe(&self, event: &TriggerEvent, progress: &mut Progress) -> Option<bool> {
        match &self.kind {
            TriggerKind::Event { .. } => {
                progress.count += self.amount(event, progress)?;
            }
            TriggerKind::Compound { rule, children } => {
                compound(*rule, children, event, progress);
            }
        }
        Some(self.is_reached(progress))
    }

    fn is_reached(&self, progress: &Progress) -> bool {
        progress.count >= self.goal
    }

    fn amount(&self, event: &TriggerEvent, progress: &mut Progress) -> Option<f64> {
        match event {
            TriggerEvent::Happened {
                event_type,
                amount,
                body,
            } => (*event_type == self.trigger_type && self.accepts(body)).then_some(*amount),
            TriggerEvent::State(now) => {
                let seen = &mut progress.state;
                match self.trigger_type.as_str() {
                    "active_session" => {
                        let session = now.session_id.as_ref()?;
                        if seen.session_id.as_ref() == Some(session) {
                            return None;
                        }
                        seen.session_id = Some(session.clone());
                        self.accepts(&Value::Null).then_some(1.0)
                    }
                    "version" => {
                        let version = now.new_version.as_ref()?;
                        if seen.new_version.as_ref() == Some(version)
                            || !self.accepts(&json!({ "version": version }))
                        {
                            return None;
                        }
                        seen.new_version = Some(version.clone());
                        Some(1.0)
                    }
                    _ => None,
                }
            }
        }
    }

    fn accepts(&self, body: &Value) -> bool {
        let TriggerKind::Event {
            predicate,
            path,
            hash,
        } = &self.kind
        else {
            return false;
        };
        let mut matched = None;
        for (pattern, part, groups_key) in [
            (path, "pathname", "path_groups"),
            (hash, "hash", "hash_groups"),
        ] {
            let Some(pattern) = pattern else { continue };
            let text = body.get(part).and_then(Value::as_str).unwrap_or_default();
            let Some(groups) = pattern.groups(text) else {
                return false;
            };
            matched.get_or_insert_with(|| body.clone())[groups_key] = groups.into();
        }
        let body = matched.as_ref().unwrap_or(body);
        predicate
            .as_ref()
            .is_none_or(|predicate| predicate.matches(body))
    }
}

fn compound(rule: Rule, children: &[Child], event: &TriggerEvent, progress: &mut Progress) {
    let reached_before = reached_children(children, progress);
    let mut reached = observe_children(rule, children, event, progress);
    match event {
        TriggerEvent::State(state) => progress.state = state.clone(),
        // The next link of a chain may be waiting for a state that already holds.
        TriggerEvent::Happened { .. }
            if rule == Rule::InOrder
                && progress.state != SessionState::default()
                && reached_before != reached_children(children, progress) =>
        {
            let state = TriggerEvent::State(progress.state.clone());
            reached = observe_children(rule, children, &state, progress);
        }
        TriggerEvent::Happened { .. } => {}
    }

    let is_met = match rule {
        Rule::Any => reached.contains(&true),
        Rule::All | Rule::InOrder => !children.is_empty() && !reached.contains(&false),
    };
    if !is_met {
        return;
    }
    progress.count += 1.0;
    for child in children {
        let own = child_progress(progress, child);
        let starts_over = match rule {
            Rule::Any => child.trigger.is_reached(own) || child.reset_on_increment,
            Rule::All | Rule::InOrder => !child.is_sticky,
        };
        if starts_over {
            own.count = 0.0;
        }
    }
}

/// Which children are at their goal after the event. In a chain, those past the first one that
/// is not do not get to see the event.
fn observe_children(
    rule: Rule,
    children: &[Child],
    event: &TriggerEvent,
    progress: &mut Progress,
) -> Vec<bool> {
    let mut is_open = true;
    children
        .iter()
        .map(|child| {
            let own = child_progress(progress, child);
            if is_open {
                child.trigger.observe(event, own);
            }
            let is_reached = child.trigger.is_reached(own);
            is_open &= rule != Rule::InOrder || is_reached;
            is_reached
        })
        .collect()
}

fn child_progress<'a>(progress: &'a mut Progress, child: &Child) -> &'a mut Progress {
    progress
        .children
        .entry(child.trigger.id.clone())
        .or_default()
}

fn reached_children(children: &[Child], progress: &Progress) -> usize {
    children
        .iter()
        .filter(|child| {
            progress
                .children
                .get(&child.trigger.id)
                .is_some_and(|progress| child.trigger.is_reached(progress))
        })
        .count()
}
