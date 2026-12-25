//! One answer of a form.

use std::time::Duration;

use indexmap::IndexMap;
use serde_json::{Value, json};

use super::inference::Inference;
use super::protocol::{InputToValidate, ValidationRequestId};
use super::tree::Scope;
use crate::model::{
    AiInference, AttributeName, AttributeValue, EmailRegistration, FormController, NodeId,
    SmsLocale, SmsRegistration, TextInputType, ToggleLayoutKind, Validation, View, ViewKind,
};
use crate::predicate::json_equal;
use crate::report::FormAnswer;

#[derive(Debug, Clone)]
pub(super) struct Field {
    pub identifier: String,
    pub scope: Scope,
    pub input: Input,
    pub attribute_name: AttributeName,
    pub validation: Validation,
    pub is_edited: bool,
    pub check: Check,
    /// When the text was last found right or wrong.
    pub settled_at: Duration,
    /// The view that carries the handlers. Absent for a child form.
    pub node: Option<NodeId>,
    /// Whether its view was switched on at least once. Until then the field is
    /// no part of its form.
    pub has_joined: bool,
    /// What the input asks of the app's model. Only number, text and
    /// multiline inputs of a form ask.
    pub ai_inference: Option<AiInference>,
    pub inference: Inference,
    /// The last text that the model answered, with the answer.
    pub answered: Option<(String, Value)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldStatus {
    /// Not answered yet.
    Pending,
    /// A text that is still being checked.
    Validating,
    Valid,
    Invalid,
    /// The check itself failed.
    Error,
}

impl FieldStatus {
    /// `status.type` of a field in `$forms`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending_validation",
            Self::Validating => "validating",
            Self::Valid => "valid",
            Self::Invalid => "invalid",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Input {
    Toggle {
        is_on: bool,
        attribute_value: Option<AttributeValue>,
    },
    Choices {
        selected: Vec<Selection>,
        min: usize,
        max: usize,
    },
    Choice {
        selected: Option<Selection>,
        is_score: bool,
    },
    Text {
        text: String,
        is_redacted: bool,
    },
    Email {
        text: String,
        registration: Option<EmailRegistration>,
    },
    Sms {
        text: String,
        locales: Vec<SmsLocale>,
        locale: usize,
    },
    /// Answered once the child form is submitted.
    ChildForm(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Selection {
    /// Tells options apart: the identifier, or else the reporting value.
    pub key: Value,
    pub value: Value,
    pub attribute: Option<AttributeValue>,
}

/// The check of the current text. The host judges addresses and numbers, any
/// other text only waits for a pause in the typing.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) enum Check {
    #[default]
    Idle,
    Scheduled {
        at: Duration,
        attempts: u32,
    },
    Waiting {
        request: ValidationRequestId,
        attempts: u32,
    },
    /// Holds the address as the host wants it reported.
    Passed(String),
    Rejected,
    Failed {
        attempts: u32,
        at: Duration,
    },
}

/// The user stops typing for this long before a text is checked.
const TYPING_PAUSE: Duration = Duration::from_secs(1);
const FIRST_RETRY_PAUSE: Duration = Duration::from_secs(3);
const LONGEST_RETRY_PAUSE: Duration = Duration::from_secs(15);

impl Selection {
    pub fn new(
        identifier: Option<&str>,
        value: &Value,
        attribute: Option<&AttributeValue>,
    ) -> Self {
        Self {
            key: identifier.map_or_else(|| value.clone(), Value::from),
            value: value.clone(),
            attribute: attribute.cloned(),
        }
    }

    pub fn is_same_option(&self, other: &Self) -> bool {
        json_equal(&self.key, &other.key, false)
    }
}

impl Field {
    fn new(identifier: &str, scope: Scope, input: Input, validation: &Validation) -> Self {
        Self {
            identifier: identifier.to_owned(),
            scope,
            input,
            attribute_name: AttributeName::default(),
            validation: validation.clone(),
            is_edited: false,
            check: Check::Idle,
            settled_at: Duration::ZERO,
            node: None,
            has_joined: false,
            ai_inference: None,
            inference: Inference::Idle,
            answered: None,
        }
    }

    pub fn for_child_form(controller: &FormController, form: usize, scope: Scope) -> Self {
        Self::new(
            &controller.identifier,
            scope,
            Input::ChildForm(form),
            &Validation::default(),
        )
    }

    /// The field a view creates, if it is the kind that does.
    pub fn for_view(view: &View, scope: Scope) -> Option<Self> {
        let toggle = |attribute_value: &Option<AttributeValue>| Input::Toggle {
            is_on: false,
            attribute_value: attribute_value.clone(),
        };
        let nothing_chosen = |is_score| Input::Choice {
            selected: None,
            is_score,
        };
        let no_attribute = AttributeName::default();
        let (identifier, input, attribute_name, validation) = match &view.kind {
            ViewKind::CheckboxController(it) => (
                &it.identifier,
                Input::Choices {
                    selected: Vec::new(),
                    min: it.min_selection.unwrap_or(0),
                    max: it.max_selection.unwrap_or(usize::MAX),
                },
                &no_attribute,
                &it.validation,
            ),
            ViewKind::RadioController(it) => (
                &it.identifier,
                nothing_chosen(false),
                &it.attribute_name,
                &it.validation,
            ),
            ViewKind::ScoreController(it) => (
                &it.identifier,
                nothing_chosen(true),
                &it.attribute_name,
                &it.validation,
            ),
            ViewKind::Score(it) => (
                &it.identifier,
                nothing_chosen(true),
                &it.attribute_name,
                &it.validation,
            ),
            ViewKind::Toggle(it) => (
                &it.identifier,
                toggle(&it.attribute_value),
                &it.attribute_name,
                &it.validation,
            ),
            ViewKind::ToggleLayout(it) => match &it.kind {
                ToggleLayoutKind::Basic {
                    attribute_name,
                    attribute_value,
                    validation,
                } => (
                    &it.identifier,
                    toggle(attribute_value),
                    attribute_name,
                    validation,
                ),
                _ => return None,
            },
            ViewKind::Dropdown(it) => {
                let default = it.default_value.as_ref().and_then(|value| {
                    let same = |option: &&crate::model::DropdownOption| {
                        json_equal(&option.reporting_value, value, false)
                    };
                    it.options.iter().find(same)
                });
                let input = Input::Choice {
                    selected: default.map(|option| {
                        Selection::new(
                            None,
                            &option.reporting_value,
                            option.attribute_value.as_ref(),
                        )
                    }),
                    is_score: false,
                };
                (&it.identifier, input, &it.attribute_name, &it.validation)
            }
            ViewKind::TextInput(it) => {
                let text = String::new();
                let input = match it.input_type {
                    TextInputType::Email => Input::Email {
                        text,
                        registration: it.email_registration.clone(),
                    },
                    TextInputType::Sms => Input::Sms {
                        text,
                        locales: it.locales.clone(),
                        locale: 0,
                    },
                    TextInputType::Number | TextInputType::Text | TextInputType::TextMultiline => {
                        Input::Text {
                            text,
                            is_redacted: it.redact_input,
                        }
                    }
                };
                (&it.identifier, input, &it.attribute_name, &it.validation)
            }
            _ => return None,
        };
        let ai_inference = match (&view.kind, &input) {
            (ViewKind::TextInput(it), Input::Text { .. }) if scope.form.is_some() => {
                it.ai_inference.clone()
            }
            _ => None,
        };
        Some(Self {
            attribute_name: attribute_name.clone(),
            node: Some(view.id),
            ai_inference,
            ..Self::new(identifier, scope, input, validation)
        })
    }

    /// How the answer stands by itself, whatever has become of its form.
    pub fn status(&self) -> FieldStatus {
        let is_optional = !self.validation.required;
        let judged = |is_right: bool| {
            if !self.is_edited && !is_optional {
                FieldStatus::Pending
            } else if is_right {
                FieldStatus::Valid
            } else {
                FieldStatus::Invalid
            }
        };
        match &self.input {
            Input::Toggle { is_on, .. } => judged(*is_on || is_optional),
            Input::Choices { selected, min, max } => judged(
                (*min..=*max).contains(&selected.len()) && (!selected.is_empty() || is_optional),
            ),
            Input::Choice { selected: None, .. } => FieldStatus::Pending,
            Input::Sms { .. } if !self.is_edited => FieldStatus::Pending,
            Input::Text { text, .. } | Input::Email { text, .. } | Input::Sms { text, .. }
                if text.is_empty() =>
            {
                judged(is_optional)
            }
            _ if self.is_inferring() => FieldStatus::Validating,
            _ => match self.check {
                Check::Scheduled { .. } | Check::Waiting { .. } => FieldStatus::Validating,
                Check::Rejected => FieldStatus::Invalid,
                Check::Failed { .. } => FieldStatus::Error,
                Check::Idle | Check::Passed(_) => FieldStatus::Valid,
            },
        }
    }

    /// Whether the answer keeps its form from being valid.
    pub fn is_wrong(&self) -> bool {
        match self.status() {
            FieldStatus::Invalid => true,
            FieldStatus::Pending => self.validation.required,
            _ => false,
        }
    }

    /// Plans the check of a text that the user changed.
    pub fn plan_check(&mut self, now: Duration) {
        let has_text = self.input.text().is_some_and(|it| !it.is_empty());
        self.check = if has_text && self.scope.form.is_some() {
            Check::Scheduled {
                at: now.saturating_add(TYPING_PAUSE),
                attempts: 0,
            }
        } else {
            Check::Idle
        };
    }

    /// When the planned check runs, unless the text changes first.
    pub fn next_check(&self) -> Option<Duration> {
        match self.check {
            Check::Scheduled { at, .. } => Some(at),
            _ => None,
        }
    }

    /// When a check that failed is worth another try.
    pub fn next_retry(&self) -> Option<Duration> {
        match self.check {
            Check::Failed { attempts, at } => Some(at.saturating_add(retry_pause(attempts))),
            _ => None,
        }
    }

    /// Plans a check that failed once more.
    pub fn repeat_check(&mut self, now: Duration) {
        if let Check::Failed { attempts, .. } = self.check {
            self.check = Check::Scheduled { at: now, attempts };
        }
    }

    /// Does the check that is planned. Returns what only the host can tell.
    pub fn run_check(&mut self, request: ValidationRequestId) -> Option<InputToValidate> {
        let Check::Scheduled { at, attempts } = self.check else {
            return None;
        };
        let question = self.question();
        self.check = match (&question, &self.input) {
            (Some(_), _) => Check::Waiting { request, attempts },
            (None, Input::Text { .. }) => Check::Idle,
            (None, _) => Check::Rejected,
        };
        self.settled_at = at;
        question
    }

    fn question(&self) -> Option<InputToValidate> {
        let text = self.input.text()?.trim();
        if text.is_empty() {
            return None;
        }
        match &self.input {
            Input::Email { .. } => Some(InputToValidate::Email(text.to_owned())),
            Input::Sms { .. } => {
                let locale = self.input.locale()?;
                let registration = locale.registration.as_ref();
                Some(InputToValidate::Sms {
                    number: text.to_owned(),
                    country_code: locale.country_code.clone(),
                    prefix: locale.prefix.clone(),
                    sender_id: registration
                        .map(|SmsRegistration::OptIn { sender_id }| sender_id.clone()),
                })
            }
            _ => None,
        }
    }

    /// The address or number as the host wants it reported.
    fn address(&self) -> Option<String> {
        match &self.check {
            Check::Passed(address) => Some(address.clone()),
            _ => None,
        }
    }

    /// The answer to report. `None` when there is nothing to say.
    pub fn answer(&self) -> Option<FormAnswer> {
        match &self.input {
            Input::Toggle { is_on, .. } => Some(FormAnswer::Toggle(*is_on)),
            Input::Choices { selected, .. } => Some(FormAnswer::MultipleChoice(
                selected.iter().map(|it| it.value.clone()).collect(),
            )),
            Input::Choice { selected, is_score } => selected.as_ref().map(|it| {
                let value = it.value.clone();
                if *is_score {
                    FormAnswer::Score(value)
                } else {
                    FormAnswer::SingleChoice(value)
                }
            }),
            Input::Text {
                is_redacted: true, ..
            } => Some(FormAnswer::RedactedText),
            Input::Text { text, .. } => Some(FormAnswer::Text(text.clone())),
            Input::Email { .. } => self.address().map(FormAnswer::Email),
            Input::Sms { .. } => self.address().map(FormAnswer::Sms),
            Input::ChildForm(_) => None,
        }
    }

    /// The field as predicates see it, whether or not it is valid.
    pub fn payload(&self) -> Value {
        let kind = match &self.input {
            Input::Toggle { .. } => "toggle",
            Input::Choices { .. } => "multiple_choice",
            Input::Choice { is_score: true, .. } => "score",
            Input::Choice { .. } => "single_choice",
            Input::Text { .. } => "text_input",
            Input::Email { .. } => "email_input",
            Input::Sms { .. } => "sms_input",
            Input::ChildForm(_) => "form",
        };
        let mut payload = json!({ "type": kind, "status": { "type": self.status().as_str() } });
        let is_untouched_number = matches!(self.input, Input::Sms { .. }) && !self.is_edited;
        let value = self.input.state_value();
        if !value.is_null() && !is_untouched_number {
            payload["value"] = value;
        }
        if let Some(ai) = self.inference_payload() {
            payload["status"]["ai"] = ai;
        }
        payload
    }

    /// Puts `value` under the name of this field. Of several fields with one
    /// name, one that the user changed counts more than an untouched one.
    pub fn enter<T>(&self, values: &mut IndexMap<String, T>, value: T) {
        if self.is_edited || !values.contains_key(&self.identifier) {
            values.insert(self.identifier.clone(), value);
        }
    }

    /// The value for `attribute_name`. As on the web, a text or a number is
    /// taken as it was typed.
    pub fn attribute(&self) -> Option<AttributeValue> {
        match &self.input {
            Input::Toggle {
                is_on,
                attribute_value,
            } => attribute_value.clone().filter(|_| *is_on),
            Input::Choice { selected, .. } => selected.as_ref()?.attribute.clone(),
            Input::Text { text, .. } | Input::Sms { text, .. } => {
                (!text.is_empty()).then(|| AttributeValue::Text(text.clone()))
            }
            Input::Email { .. } => self.address().map(AttributeValue::Text),
            Input::Choices { .. } | Input::ChildForm(_) => None,
        }
    }
}

fn retry_pause(attempts: u32) -> Duration {
    let doublings = attempts.saturating_sub(1).min(8);
    (FIRST_RETRY_PAUSE * 2_u32.pow(doublings)).min(LONGEST_RETRY_PAUSE)
}

impl Input {
    pub fn locale(&self) -> Option<&SmsLocale> {
        match self {
            Self::Sms {
                locales, locale, ..
            } => locales.get(*locale),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text { text, .. } | Self::Email { text, .. } | Self::Sms { text, .. } => {
                Some(text)
            }
            _ => None,
        }
    }

    /// What `set_form_value` stores.
    pub fn state_value(&self) -> Value {
        match self {
            Self::Toggle { is_on, .. } => (*is_on).into(),
            Self::Choices { selected, .. } => selected.iter().map(|it| it.value.clone()).collect(),
            Self::Choice { selected, .. } => selected
                .as_ref()
                .map(|it| it.value.clone())
                .unwrap_or_default(),
            Self::Text { text, .. } | Self::Email { text, .. } | Self::Sms { text, .. } => {
                text.as_str().into()
            }
            Self::ChildForm(_) => Value::Null,
        }
    }
}
