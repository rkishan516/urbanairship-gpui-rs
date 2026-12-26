//! Changes that the user makes to inputs.

use serde_json::Value;

use super::SceneState;
use super::field::{Check, Field, Input, Selection};
use super::protocol::{InputVerdict, SceneEffect, ValidationRequestId};
use crate::model::{AttributeValue, EventKind, NodeId, ToggleLayoutKind, View, ViewKind};

/// The option that a checkbox, radio button or toggle layout stands for.
pub(super) fn option_of(view: &View) -> Option<Selection> {
    match &view.kind {
        ViewKind::Checkbox(it) => Some(Selection::new(
            it.identifier.as_deref(),
            &it.reporting_value,
            None,
        )),
        ViewKind::RadioInput(it) => Some(Selection::new(
            it.identifier.as_deref(),
            &it.reporting_value,
            it.attribute_value.as_ref(),
        )),
        ViewKind::ToggleLayout(it) => {
            let (value, attribute) = match &it.kind {
                ToggleLayoutKind::Basic { .. } => return None,
                ToggleLayoutKind::Checkbox { reporting_value } => (reporting_value, None),
                ToggleLayoutKind::Radio {
                    reporting_value,
                    attribute_value,
                }
                | ToggleLayoutKind::Score {
                    reporting_value,
                    attribute_value,
                } => (reporting_value, attribute_value.as_ref()),
            };
            Some(Selection::new(Some(&it.identifier), value, attribute))
        }
        _ => None,
    }
}

impl SceneState {
    /// Changes the field behind `node`, unless the input is off. `edit` tells
    /// whether the user answered, if only with the same answer again.
    fn edit_input(&mut self, node: NodeId, edit: impl FnOnce(&mut Input) -> bool) {
        if !self.is_enabled(node) {
            return;
        }
        let Some(index) = self.nodes.get(&node).and_then(|it| it.field) else {
            return;
        };
        if edit(&mut self.fields[index].input) {
            self.field_changed(index, node);
        }
    }

    /// Which of the inputs of a field `node` belongs to.
    fn field_view(&self, field: usize, node: NodeId) -> usize {
        let views = &self.fields[field].views;
        let mut around = self.up_from(node);
        around
            .find_map(|node| views.iter().position(|it| it.node == node))
            .unwrap_or_default()
    }

    /// The user answered with the input `node`.
    fn field_changed(&mut self, index: usize, node: NodeId) {
        let now = self.clock;
        let used = self.field_view(index, node);
        let field = &mut self.fields[index];
        field.take_rule(used);
        field.is_edited = true;
        field.plan_check(now);
        field.plan_inference(self.text_inference, now);
        let form = field.form;
        let is_text = field.input.text().is_some();
        let on_edit = field.rule.validation.on_edit.clone();
        let node = field.views[used].node;
        if let Some(form) = form {
            self.take_mode(node);
            self.forms[form].input_changed(is_text, now);
        }
        let Some(view) = self.nodes.get(&node).map(|it| it.view.clone()) else {
            return;
        };
        let origin = self.origin(node);
        for handler in &view.common.event_handlers {
            if handler.event == EventKind::FormInput {
                self.enqueue(&handler.outcomes, &origin);
            }
        }
        // A plain toggle has no signals on the web.
        if form.is_some() && !matches!(view.kind, ViewKind::Toggle(_)) {
            self.enqueue(&on_edit, &origin);
        }
    }

    /// A tap on a checkbox, radio button, toggle or toggle layout.
    pub(super) fn tap_input(&mut self, node: NodeId) {
        let option = self.nodes.get(&node).and_then(|it| option_of(&it.view));
        self.edit_input(node, |input| match (input, option) {
            (Input::Toggle { is_on, .. }, None) => {
                *is_on = !*is_on;
                true
            }
            (Input::Choices { selected, .. }, Some(option)) => {
                let count = selected.len();
                selected.retain(|it| !it.is_same_option(&option));
                if selected.len() == count {
                    selected.push(option);
                }
                selected.len() != count
            }
            (Input::Choice { selected, .. }, Some(option)) => {
                *selected = Some(option);
                true
            }
            _ => false,
        });
    }

    pub(super) fn change_text(&mut self, node: NodeId, new_text: String) {
        self.edit_input(node, |input| match input {
            Input::Text { text, .. } | Input::Email { text, .. } | Input::Sms { text, .. }
                if *text != new_text =>
            {
                *text = new_text;
                true
            }
            _ => false,
        });
    }

    /// Another country has the number checked again. The answer itself is the
    /// same, so nothing runs that waits for an edit.
    pub(super) fn select_locale(&mut self, node: NodeId, index: usize) {
        if !self.is_enabled(node) {
            return;
        }
        let Some(field) = self.nodes.get(&node).and_then(|it| it.field) else {
            return;
        };
        let used = self.field_view(field, node);
        let field = &mut self.fields[field];
        let count = match &self.nodes.get(&node).map(|it| &it.view.kind) {
            Some(ViewKind::TextInput(it)) => it.locales.len(),
            _ => 0,
        };
        if index >= count {
            return;
        }
        field.take_rule(used);
        match &mut field.input {
            Input::Sms { locale, .. } if *locale != index => *locale = index,
            _ => return,
        }
        field.plan_check(self.clock);
        if let Some(form) = field.form {
            self.forms[form].input_changed(false, self.clock);
        }
    }

    pub(super) fn select_option(&mut self, node: NodeId, index: usize) {
        let option = self.nodes.get(&node).and_then(|it| match &it.view.kind {
            ViewKind::Dropdown(dropdown) => dropdown.options.get(index),
            _ => None,
        });
        let Some(option) =
            option.map(|it| Selection::new(None, &it.reporting_value, it.attribute_value.as_ref()))
        else {
            return;
        };
        self.edit_input(node, |input| match input {
            Input::Choice { selected, .. } if selected.as_ref() != Some(&option) => {
                *selected = Some(option);
                true
            }
            _ => false,
        });
    }

    /// Puts the empty text in the place of the answer, which is the value of
    /// the first entry on the web. A required dropdown hides that entry there.
    pub(super) fn clear_option(&mut self, node: NodeId) {
        let is_optional = self.nodes.get(&node).is_some_and(|it| match &it.view.kind {
            ViewKind::Dropdown(dropdown) => !dropdown.validation.required,
            _ => false,
        });
        if !is_optional {
            return;
        }
        let no_answer = Selection::new(None, &Value::String(String::new()), None);
        self.edit_input(node, |input| match input {
            Input::Choice {
                selected: Some(selected),
                ..
            } if *selected != no_answer => {
                *selected = no_answer;
                true
            }
            _ => false,
        });
    }

    pub(super) fn select_score(&mut self, node: NodeId, score: i64) {
        let is_in_range = self.nodes.get(&node).is_some_and(|it| match &it.view.kind {
            ViewKind::Score(it) => {
                let numbers = it.style.numbers();
                numbers.is_some_and(|numbers| numbers.contains(&score))
            }
            _ => false,
        });
        if !is_in_range {
            return;
        }
        // As on the web, the attribute gets the number as text.
        let attribute = AttributeValue::Text(score.to_string());
        let option = Selection::new(None, &score.into(), Some(&attribute));
        self.edit_input(node, |input| match input {
            Input::Choice { selected, .. } => {
                *selected = Some(option);
                true
            }
            _ => false,
        });
    }

    /// Checks the texts whose pause for typing is over.
    pub(super) fn refresh_checks(&mut self) -> bool {
        let mut has_changed = false;
        for field in &mut self.fields {
            if field.next_check().is_none_or(|at| at > self.clock) {
                continue;
            }
            has_changed = true;
            let request = ValidationRequestId(self.next_request);
            if let Some(input) = field.run_check(request) {
                self.next_request += 1;
                self.effects
                    .push(SceneEffect::ValidateInput { request, input });
            }
        }
        has_changed
    }

    pub(super) fn input_validated(&mut self, request: ValidationRequestId, verdict: InputVerdict) {
        let now = self.clock;
        let asked = |field: &&mut Field| matches!(field.check, Check::Waiting { request: it, .. } if it == request);
        let Some(field) = self.fields.iter_mut().find(asked) else {
            return;
        };
        let Check::Waiting { attempts, .. } = field.check else {
            return;
        };
        field.check = match verdict {
            InputVerdict::Valid(address) => Check::Passed(address),
            InputVerdict::Invalid => Check::Rejected,
            InputVerdict::Unavailable => Check::Failed {
                attempts: attempts + 1,
                at: now,
            },
        };
        field.settled_at = now;
    }

    /// Runs `on_toggle_on` and `on_toggle_off`, also when a layout goes off
    /// because the user chose another option.
    pub(super) fn refresh_toggle_layouts(&mut self) -> bool {
        let mut has_changed = false;
        for index in 0..self.toggle_layouts.len() {
            let (node, was_on) = self.toggle_layouts[index];
            let is_on = self.is_selected(node);
            if is_on == was_on {
                continue;
            }
            self.toggle_layouts[index].1 = is_on;
            has_changed = true;
            let view = self.nodes.get(&node).map(|it| it.view.clone());
            if let Some(ViewKind::ToggleLayout(it)) = view.as_ref().map(|it| &it.kind) {
                let outcomes = if is_on {
                    &it.on_toggle_on
                } else {
                    &it.on_toggle_off
                };
                self.enqueue(outcomes, &self.origin(node));
            }
        }
        has_changed
    }
}
