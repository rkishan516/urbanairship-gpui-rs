//! Changes that the user makes to inputs.

use serde_json::Value;

use super::SceneState;
use super::field::{Check, Field, FieldStatus, Input, Selection};
use super::protocol::{InputVerdict, ValidationRequestId};
use crate::model::{EventKind, NodeId, ScoreStyle, ToggleLayoutKind, View, ViewKind};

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
    /// Changes the field behind `node`, unless the input is off or `edit`
    /// leaves it as it was.
    fn edit_input(&mut self, node: NodeId, edit: impl FnOnce(&mut Input)) {
        if !self.is_enabled(node) {
            return;
        }
        let Some(index) = self.nodes.get(&node).and_then(|it| it.field) else {
            return;
        };
        let mut input = self.fields[index].input.clone();
        edit(&mut input);
        if self.fields[index].input != input {
            self.fields[index].input = input;
            self.field_changed(index);
        }
    }

    fn field_changed(&mut self, index: usize) {
        let was_invalid = self.fields[index].status == FieldStatus::Invalid;
        let field = &mut self.fields[index];
        field.is_edited = true;
        field.changed_at = self.clock;
        field.check = Check::Idle;
        field.plan_inference(self.text_inference, self.clock);
        // An error stays up while the input is still wrong.
        field.status = if was_invalid && field.verdict() == Some(FieldStatus::Invalid) {
            FieldStatus::Invalid
        } else {
            FieldStatus::Pending
        };
        let (node, form) = (field.node, field.scope.form);
        if let Some(form) = form {
            self.forms[form].input_changed();
        }
        let Some(node) = node else { return };
        let Some(view) = self.nodes.get(&node).map(|it| it.view.clone()) else {
            return;
        };
        let origin = self.origin(node);
        for handler in &view.common.event_handlers {
            if handler.event == EventKind::FormInput {
                self.enqueue(&handler.outcomes, &origin);
            }
        }
    }

    /// A tap on a checkbox, radio button, toggle or toggle layout.
    pub(super) fn tap_input(&mut self, node: NodeId) {
        let option = self.nodes.get(&node).and_then(|it| option_of(&it.view));
        self.edit_input(node, |input| match (input, option) {
            (Input::Toggle { is_on, .. }, None) => *is_on = !*is_on,
            (Input::Choices { selected, max, .. }, Some(option)) => {
                let count = selected.len();
                selected.retain(|it| !it.is_same_option(&option));
                if selected.len() == count && count < *max {
                    selected.push(option);
                }
            }
            (Input::Choice { selected, .. }, Some(option)) => *selected = Some(option),
            _ => {}
        });
    }

    pub(super) fn change_text(&mut self, node: NodeId, new_text: String) {
        self.edit_input(node, |input| {
            if let Input::Text { text, .. } | Input::Email { text, .. } | Input::Sms { text, .. } =
                input
            {
                *text = new_text;
            }
        });
    }

    pub(super) fn select_locale(&mut self, node: NodeId, index: usize) {
        self.edit_input(node, |input| {
            if let Input::Sms {
                locales, locale, ..
            } = input
                && index < locales.len()
            {
                *locale = index;
            }
        });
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
        self.edit_input(node, |input| {
            if let Input::Choice { selected, .. } = input {
                *selected = Some(option);
            }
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
        self.edit_input(node, |input| {
            if let Input::Choice { selected, .. } = input
                && selected.is_some()
            {
                *selected = Some(no_answer);
            }
        });
    }

    pub(super) fn select_score(&mut self, node: NodeId, score: i64) {
        let is_in_range = self.nodes.get(&node).is_some_and(|it| match &it.view.kind {
            ViewKind::Score(it) => {
                let ScoreStyle::NumberRange { start, end, .. } = it.style;
                (start..=end).contains(&score)
            }
            _ => false,
        });
        if !is_in_range {
            return;
        }
        let attribute = crate::model::AttributeValue::Number(score as f64);
        let option = Selection::new(None, &score.into(), Some(&attribute));
        self.edit_input(node, |input| {
            if let Input::Choice { selected, .. } = input {
                *selected = Some(option);
            }
        });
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
