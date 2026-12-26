//! What predicates read.

use serde_json::{Map, Value, json};

use super::SceneState;
use super::tree::Scope;
use crate::model::{NodeId, ViewKind};

/// What predicates read in one scope.
#[derive(Debug, Clone)]
pub(super) struct PredicateContext {
    pub scope: Scope,
    pub state: Value,
    /// Goes up whenever `state` changes. 0 until it was worked out once.
    pub revision: u64,
}

impl PredicateContext {
    pub fn new(scope: Scope) -> Self {
        Self {
            scope,
            state: Value::Null,
            revision: 0,
        }
    }
}

impl SceneState {
    /// The state that the predicates of a view are matched against: the keys
    /// of its state controller, and the controllers around it under `$` names.
    pub fn context(&self, node: NodeId) -> &Value {
        self.nodes
            .get(&node)
            .map_or(&Value::Null, |it| &self.contexts[it.context].state)
    }

    pub(super) fn refresh_contexts(&mut self) -> bool {
        let mut has_changed = false;
        for index in 0..self.contexts.len() {
            let state = self.compute_context(self.contexts[index].scope);
            let context = &mut self.contexts[index];
            if context.state != state {
                context.state = state;
                context.revision += 1;
                has_changed = true;
            }
        }
        if has_changed {
            self.restart_validations();
        }
        has_changed
    }

    fn compute_context(&self, scope: Scope) -> Value {
        let mut context = self.variables[scope.variables].current();
        let mut put = |key: &str, current: Value| {
            let current = Map::from_iter([("current".into(), current)]);
            context.insert(key.into(), current.into());
        };
        put("$forms", self.form_payload(scope.form));
        // One pager speaks for all, also to views inside another one.
        let is_paused = |it: usize| self.pager_states[it].is_paused;
        put(
            "$pagers",
            json!({ "paused": self.first_pager.is_some_and(is_paused) }),
        );
        put("$video", self.videos.payload(scope.video));
        put(
            "$asyncView",
            match scope.async_view {
                Some(index) => self.async_views[index].payload(),
                None => json!({ "status": "idle" }),
            },
        );
        put(
            "$grids",
            json!({ "conditions": self.grid_conditions(scope.grid) }),
        );
        if let Some(is_available) = self.text_inference {
            put("$ai", json!({ "text_input_inference": is_available }));
        }
        context.insert("$environment".into(), self.environment.to_payload());
        context.into()
    }

    fn grid_conditions(&self, grid: Option<usize>) -> Map<String, Value> {
        let Some((node, width)) = grid.map(|it| self.grids[it]) else {
            return Map::new();
        };
        let Some(ViewKind::Grid(grid)) = self.nodes.get(&node).map(|it| &it.view.kind) else {
            return Map::new();
        };
        let matches = |range: &crate::environment::LengthRange| {
            width.is_some_and(|width| range.contains(width))
        };
        grid.grid_state
            .conditions
            .iter()
            .filter_map(|(name, selectors)| {
                let chosen = selectors
                    .iter()
                    .find(|it| it.width.as_ref().is_none_or(matches))?;
                Some((name.clone(), chosen.value.clone()))
            })
            .collect()
    }
}
