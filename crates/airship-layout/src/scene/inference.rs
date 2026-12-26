//! Text that a model of the app reads. When the model is asked, what counts as
//! an answer and what state and reports say about it follow the Airship
//! Android SDK (Apache-2.0). The Web SDK has no counterpart.

use std::time::Duration;

use serde_json::{Value, json};

use super::SceneState;
use super::field::Field;
use super::protocol::{InferenceRequestId, SceneEffect};
use crate::report::Inferred;

/// What the model made of the text of one input, as the text is now.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) enum Inference {
    /// Nothing to ask. The scene knows of no model, the input asks for
    /// nothing, or it is empty.
    #[default]
    Idle,
    Scheduled {
        at: Duration,
    },
    Waiting {
        request: InferenceRequestId,
    },
    /// `None` when the model could not be used or gave no answer of the
    /// right shape.
    Done(Option<Value>),
}

/// The user stops typing for this long before the model is asked.
const TYPING_PAUSE: Duration = Duration::from_secs(2);

impl Field {
    fn trimmed_text(&self) -> &str {
        self.input.text().unwrap_or_default().trim()
    }

    /// Plans what to ask about the text as it is now. `is_available` is
    /// `None` in a scene that knows of no model.
    pub fn plan_inference(&mut self, is_available: Option<bool>, now: Duration) {
        let text = self.trimmed_text();
        self.inference = match (is_available, &self.answered) {
            _ if self.rule.ai_inference.is_none() || text.is_empty() => Inference::Idle,
            (None, _) => Inference::Idle,
            // A text that comes back as it was keeps its answer, also when
            // the model has gone since.
            (Some(_), Some((known, output))) if known == text => {
                Inference::Done(Some(output.clone()))
            }
            (Some(true), _) => Inference::Scheduled {
                at: now.saturating_add(TYPING_PAUSE),
            },
            (Some(false), _) => Inference::Done(None),
        };
    }

    /// Skips the rest of the pause for typing.
    pub fn hasten_inference(&mut self, now: Duration) {
        if let Inference::Scheduled { at } = &mut self.inference {
            *at = now.min(*at);
        }
    }

    /// Whether an answer of the model is still to come.
    pub fn is_inferring(&self) -> bool {
        matches!(
            self.inference,
            Inference::Scheduled { .. } | Inference::Waiting { .. }
        )
    }

    /// When the model is asked, unless the text changes first.
    pub fn next_inference(&self) -> Option<Duration> {
        match self.inference {
            Inference::Scheduled { at } => Some(at),
            _ => None,
        }
    }

    /// `status.ai` of the field in `$forms`, with the whole answer.
    pub fn inference_payload(&self) -> Option<Value> {
        match &self.inference {
            Inference::Done(Some(output)) => {
                Some(json!({ "status": "complete", "result": output }))
            }
            Inference::Done(None) => Some(json!({ "status": "failed" })),
            _ => None,
        }
    }

    /// What a form result says about the answer.
    pub fn inferred(&self) -> Option<Inferred> {
        let Inference::Done(output) = &self.inference else {
            return None;
        };
        let schema = &self.rule.ai_inference.as_ref()?.output_schema;
        Some(match output {
            Some(output) => Inferred::Success(schema.reportable(output)),
            None => Inferred::Failed,
        })
    }
}

impl SceneState {
    /// Asks the model about the texts whose pause is over.
    pub(super) fn refresh_inferences(&mut self) -> bool {
        let mut has_changed = false;
        for index in 0..self.fields.len() {
            let field = &self.fields[index];
            let Some(at) = field.next_inference() else {
                continue;
            };
            if at > self.clock {
                continue;
            }
            has_changed = true;
            let (Some(true), Some(inference)) =
                (self.text_inference, field.rule.ai_inference.clone())
            else {
                self.fields[index].inference = Inference::Done(None);
                self.fields[index].settled_at = at;
                continue;
            };
            let request = InferenceRequestId(self.next_request);
            self.next_request += 1;
            let text = field.trimmed_text().to_owned();
            self.fields[index].inference = Inference::Waiting { request };
            self.effects.push(SceneEffect::InferFromText {
                request,
                text,
                inference,
            });
        }
        has_changed
    }

    pub(super) fn text_inferred(&mut self, request: InferenceRequestId, output: Option<Value>) {
        let now = self.clock;
        let asked = |field: &&mut Field| field.inference == Inference::Waiting { request };
        let Some(field) = self.fields.iter_mut().find(asked) else {
            return;
        };
        let fits = |output: &Value| {
            let inference = field.rule.ai_inference.as_ref();
            inference.is_some_and(|it| it.output_schema.accepts(output))
        };
        let output = output.filter(fits);
        if let Some(output) = &output {
            field.answered = Some((field.trimmed_text().to_owned(), output.clone()));
        }
        field.inference = Inference::Done(output);
        field.settled_at = now;
    }
}
