use serde_json::{Map, Value, json};

const FORM: &str = "form";
const NPS: &str = "nps";

/// A form controller of a scene.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    pub identifier: String,
    /// `response_type` of the controller. A form that responds with `nps` reports as one.
    pub response_type: Option<String>,
}

impl Form {
    pub(super) fn report_type(&self) -> &'static str {
        if self.response_type.as_deref() == Some(NPS) {
            NPS
        } else {
            FORM
        }
    }
}

/// The answers that were valid when the form was submitted.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FormAnswers {
    /// The input that holds the score. Left out of the report of any other than an NPS form.
    pub score_id: Option<String>,
    /// By input identifier.
    pub answers: Vec<(String, FormAnswer)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FormAnswer {
    MultipleChoice(Vec<Value>),
    SingleChoice(Value),
    Score(Value),
    Toggle(bool),
    Text(String),
    /// Text whose definition asks not to report it.
    RedactedText,
    Email(String),
    /// The full number, with its country calling code.
    Sms(String),
    Nested {
        is_nps: bool,
        response_type: Option<String>,
        form: FormAnswers,
    },
}

impl FormAnswers {
    pub(super) fn is_reported(&self, report_type: &str) -> bool {
        report_type == FORM || self.score_id.is_some()
    }

    /// A form with another `response_type` than `nps` is reported as `user_feedback`, as Web SDK
    /// 2.25.2 does.
    pub(super) fn report(&self, report_type: &str) -> Value {
        if report_type == FORM {
            self.body(FORM, Some("user_feedback"), None)
        } else {
            self.body(NPS, Some(NPS), self.score_id.as_deref())
        }
    }

    fn body(&self, kind: &str, response_type: Option<&str>, score_id: Option<&str>) -> Value {
        let mut body = json!({ "type": kind });
        if let Some(response_type) = response_type {
            body["response_type"] = response_type.into();
        }
        if let Some(score_id) = score_id {
            body["score_id"] = score_id.into();
        }
        let children: Map<_, _> = self
            .answers
            .iter()
            .map(|(id, answer)| (id.clone(), answer.report()))
            .collect();
        body["children"] = children.into();
        body
    }
}

impl FormAnswer {
    fn report(&self) -> Value {
        match self {
            Self::MultipleChoice(values) => json!({ "type": "multiple_choice", "value": values }),
            Self::SingleChoice(value) => json!({ "type": "single_choice", "value": value }),
            Self::Score(value) => json!({ "type": "score", "value": value }),
            Self::Toggle(value) => json!({ "type": "toggle", "value": value }),
            Self::Text(value) => json!({ "type": "text_input", "value": value }),
            Self::RedactedText => {
                json!({ "type": "text_input", "value": "REDACTED", "is_redacted": true })
            }
            Self::Email(value) => json!({ "type": "email_input", "value": value }),
            Self::Sms(value) => json!({ "type": "sms_input", "value": value }),
            Self::Nested {
                is_nps,
                response_type,
                form,
            } => {
                let kind = if *is_nps { NPS } else { FORM };
                form.body(kind, response_type.as_deref(), form.score_id.as_deref())
            }
        }
    }
}
