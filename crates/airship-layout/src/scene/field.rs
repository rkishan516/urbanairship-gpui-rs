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
    pub status: FieldStatus,
    pub is_edited: bool,
    pub changed_at: Duration,
    pub check: Check,
    /// The last of `on_edit`, `on_valid` and `on_error` that ran.
    pub signal: Option<Signal>,
    /// The view that carries the handlers. Absent for a child form.
    pub node: Option<NodeId>,
    /// What the input asks of the app's model. Only number, text and
    /// multiline inputs of a form ask.
    pub ai_inference: Option<AiInference>,
    pub inference: Inference,
    /// The last text that the model answered, with the answer.
    pub answered: Option<(String, Value)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldStatus {
    /// Not checked since the last change.
    Pending,
    Valid,
    Invalid,
    /// The check itself failed.
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Signal {
    Edit,
    Valid,
    Error,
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

/// The host's check of the current text.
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

enum Judgement {
    Settled(bool),
    AskHost(InputToValidate),
}

/// Typing pauses before a check, so that half an address is not sent out.
const EMAIL_TYPING_PAUSE: Duration = Duration::from_millis(1500);
const SMS_TYPING_PAUSE: Duration = Duration::from_millis(1000);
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
            status: FieldStatus::Pending,
            is_edited: false,
            changed_at: Duration::ZERO,
            check: Check::Idle,
            signal: None,
            node: None,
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

    fn judge(&self) -> Judgement {
        let is_optional = !self.validation.required;
        Judgement::Settled(match &self.input {
            Input::Toggle { is_on, .. } => *is_on || is_optional,
            Input::Choices { selected, min, max } => {
                (*min..=*max).contains(&selected.len()) && (!selected.is_empty() || is_optional)
            }
            Input::Choice { selected, .. } => selected.is_some() || is_optional,
            Input::Text { text, .. } => !text.trim().is_empty() || is_optional,
            Input::Email { text, .. } | Input::Sms { text, .. } if text.trim().is_empty() => {
                is_optional
            }
            Input::Email { text, .. } => {
                return Judgement::AskHost(InputToValidate::Email(text.trim().to_owned()));
            }
            Input::Sms { text, .. } => match self.input.locale() {
                Some(locale) if has_plausible_length(text, locale) => {
                    return Judgement::AskHost(InputToValidate::Sms {
                        number: text.trim().to_owned(),
                        country_code: locale.country_code.clone(),
                        prefix: locale.prefix.clone(),
                        sender_id: locale
                            .registration
                            .as_ref()
                            .map(|SmsRegistration::OptIn { sender_id }| sender_id.clone()),
                    });
                }
                _ => false,
            },
            Input::ChildForm(_) => true,
        })
    }

    /// The status after a check, or `None` while an answer of the host is
    /// out.
    pub fn verdict(&self) -> Option<FieldStatus> {
        if self.is_inferring() {
            return None;
        }
        let is_valid = match self.judge() {
            Judgement::Settled(is_valid) => is_valid,
            Judgement::AskHost(_) => match self.check {
                Check::Passed(_) => true,
                Check::Rejected => false,
                Check::Failed { .. } => return Some(FieldStatus::Error),
                Check::Idle | Check::Scheduled { .. } | Check::Waiting { .. } => return None,
            },
        };
        Some(if is_valid {
            FieldStatus::Valid
        } else {
            FieldStatus::Invalid
        })
    }

    /// Plans the host's check. `is_urgent` skips the pause for typing.
    pub fn schedule_check(&mut self, now: Duration, is_urgent: bool) {
        // A field may also lack a verdict because the app's model still
        // reads it. That is not planned here.
        if matches!(self.judge(), Judgement::Settled(_)) {
            return;
        }
        self.check = match std::mem::take(&mut self.check) {
            Check::Idle | Check::Scheduled { attempts: 0, .. } if is_urgent => Check::Scheduled {
                at: now,
                attempts: 0,
            },
            Check::Idle => Check::Scheduled {
                at: self.changed_at + self.typing_pause(),
                attempts: 0,
            },
            Check::Failed { attempts, at } => Check::Scheduled {
                at: at + retry_pause(attempts),
                attempts,
            },
            other => other,
        };
    }

    pub fn is_retry_due(&self, now: Duration) -> bool {
        matches!(self.check, Check::Failed { attempts, at } if at + retry_pause(attempts) <= now)
    }

    /// When the host is asked next. `None` while nothing is planned.
    pub fn next_check(&self) -> Option<Duration> {
        match self.check {
            Check::Scheduled { at, .. } if self.verdict().is_none() => Some(at),
            Check::Failed { attempts, at } => Some(at + retry_pause(attempts)),
            _ => None,
        }
    }

    /// What to ask the host now, if a planned check is due.
    pub fn take_due_check(
        &mut self,
        now: Duration,
        request: ValidationRequestId,
    ) -> Option<InputToValidate> {
        let Check::Scheduled { at, attempts } = self.check else {
            return None;
        };
        let Judgement::AskHost(input) = self.judge() else {
            return None;
        };
        (at <= now).then(|| {
            self.check = Check::Waiting { request, attempts };
            input
        })
    }

    fn typing_pause(&self) -> Duration {
        match self.input {
            Input::Email { .. } => EMAIL_TYPING_PAUSE,
            _ => SMS_TYPING_PAUSE,
        }
    }

    /// The answer to report. `None` when the user left the field empty.
    pub fn answer(&self) -> Option<FormAnswer> {
        let checked = |text: &str| match &self.check {
            Check::Passed(address) => address.clone(),
            _ => text.trim().to_owned(),
        };
        match &self.input {
            Input::Toggle { is_on, .. } => Some(FormAnswer::Toggle(*is_on)),
            Input::Choices { selected, .. } => (!selected.is_empty()).then(|| {
                FormAnswer::MultipleChoice(selected.iter().map(|it| it.value.clone()).collect())
            }),
            Input::Choice { selected, is_score } => selected.as_ref().map(|it| {
                let value = it.value.clone();
                if *is_score {
                    FormAnswer::Score(value)
                } else {
                    FormAnswer::SingleChoice(value)
                }
            }),
            Input::Text { text, .. } | Input::Email { text, .. } | Input::Sms { text, .. }
                if text.trim().is_empty() =>
            {
                None
            }
            Input::Text {
                is_redacted: true, ..
            } => Some(FormAnswer::RedactedText),
            Input::Text { text, .. } => Some(FormAnswer::Text(text.trim().to_owned())),
            Input::Email { text, .. } => Some(FormAnswer::Email(checked(text))),
            Input::Sms { text, .. } => Some(FormAnswer::Sms(checked(text))),
            Input::ChildForm(_) => None,
        }
    }

    /// Puts `value` under the name of this field. Of several fields with one
    /// name, one that the user changed counts more than an untouched one.
    pub fn enter<T>(&self, values: &mut IndexMap<String, T>, value: T) {
        if self.is_edited || !values.contains_key(&self.identifier) {
            values.insert(self.identifier.clone(), value);
        }
    }

    pub fn attribute(&self) -> Option<AttributeValue> {
        match &self.input {
            Input::Toggle {
                is_on,
                attribute_value,
            } => attribute_value.clone().filter(|_| *is_on),
            Input::Choice { selected, .. } => selected.as_ref()?.attribute.clone(),
            Input::Text { text, .. } => {
                let text = text.trim();
                (!text.is_empty()).then(|| AttributeValue::Text(text.to_owned()))
            }
            Input::Email { .. } | Input::Sms { .. } => match self.answer()? {
                FormAnswer::Email(address) | FormAnswer::Sms(address) => {
                    Some(AttributeValue::Text(address))
                }
                _ => None,
            },
            Input::Choices { .. } | Input::ChildForm(_) => None,
        }
    }
}

fn retry_pause(attempts: u32) -> Duration {
    let doublings = attempts.saturating_sub(1).min(8);
    (FIRST_RETRY_PAUSE * 2_u32.pow(doublings)).min(LONGEST_RETRY_PAUSE)
}

/// Rejects numbers that are obviously too short or long without a request.
fn has_plausible_length(text: &str, locale: &SmsLocale) -> bool {
    let digits = text.chars().filter(|it| it.is_numeric()).count();
    let hints = locale.validation_hints;
    digits >= hints.min_digits.unwrap_or(0) && digits <= hints.max_digits.unwrap_or(usize::MAX)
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

    /// The input as predicates see it, whether or not it is valid.
    pub fn payload(&self) -> Value {
        let kind = match self {
            Self::Toggle { .. } => "toggle",
            Self::Choices { .. } => "multiple_choice",
            Self::Choice { is_score: true, .. } => "score",
            Self::Choice { .. } => "single_choice",
            Self::Text { text, is_redacted } => {
                if *is_redacted && !text.trim().is_empty() {
                    return FormAnswer::RedactedText.to_json();
                }
                "text_input"
            }
            Self::Email { .. } => "email_input",
            Self::Sms { .. } => "sms_input",
            Self::ChildForm(_) => "form",
        };
        let mut payload = json!({ "type": kind });
        let value = self.state_value();
        if !value.is_null() {
            payload["value"] = value;
        }
        payload
    }
}
