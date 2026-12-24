//! What predicates read.

use serde_json::{Map, Value, json};

use super::SceneState;
use super::tree::Scope;
use crate::model::{NodeId, ViewKind};

impl SceneState {
    /// The state that the predicates of a view are matched against: the keys
    /// of its state controller, and the controllers around it under `$` names.
    pub fn context(&self, node: NodeId) -> &Value {
        self.nodes
            .get(&node)
            .map_or(&Value::Null, |it| &self.contexts[it.context].1)
    }

    pub(super) fn refresh_contexts(&mut self) -> bool {
        let mut has_changed = false;
        for index in 0..self.contexts.len() {
            let current = self.compute_context(self.contexts[index].0);
            if self.contexts[index].1 != current {
                self.contexts[index].1 = current;
                has_changed = true;
            }
        }
        has_changed
    }

    fn compute_context(&self, scope: Scope) -> Value {
        let mut context = self.variables[scope.variables].current();
        let mut put = |key: &str, current: Value| {
            context.insert(key.into(), json!({ "current": current }));
        };
        put("$forms", self.form_payload(scope.form));
        let pager = self.pagers.get(scope.pager.unwrap_or(0));
        put(
            "$pagers",
            json!({ "paused": pager.is_some_and(|it| it.is_paused) }),
        );
        put("$video", self.videos.payload(scope.video));
        put(
            "$asyncView",
            match scope.async_view {
                Some(index) => self.async_views[index].payload(),
                None => json!({ "status": "idle" }),
            },
        );
        put("$ai", json!({ "text_input_inference": false }));
        put(
            "$grids",
            json!({ "conditions": self.grid_conditions(scope.grid) }),
        );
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
