//! What a scene reports, as data.
//!
//! [`Report::body`] is the event's own body. The message id, campaigns and
//! experiments around it are the job of whoever sends the event.

use std::time::Duration;

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use crate::model::{EmailRegistration, SmsRegistration};
use crate::name;

#[derive(Debug, Clone, PartialEq)]
pub enum Report {
    Displayed,
    Resolved {
        resolution: Resolution,
        display_time: Duration,
    },
    ButtonTapped(Interaction),
    /// A gesture on a pager.
    GesturePerformed(Interaction),
    /// An automated action of a page ran.
    PageActionRun(Interaction),
    PageViewed(PageView),
    PageSwiped(PageSwipe),
    PagerCompleted(PagerCompletion),
    /// Sent for every pager once the scene is over.
    PagerSummary {
        pager_identifier: String,
        viewed_pages: Vec<ViewedPage>,
    },
    FormDisplayed(FormInfo),
    FormSubmitted(FormResult),
}

/// How a display ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    ButtonClick {
        button_identifier: String,
    },
    /// A tap on the message itself. Only legacy banners have this.
    MessageClick,
    UserDismissed,
    TimedOut,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Interaction {
    pub identifier: String,
    pub reporting_metadata: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageView {
    pub pager_identifier: String,
    pub page_identifier: String,
    /// Position in the pages visited so far for a branching pager.
    pub page_index: usize,
    /// How often this page has been shown, this time included.
    pub viewed_count: usize,
    pub page_count: PageCount,
    pub completed: bool,
    /// The pages before this one.
    pub page_history: Vec<ViewedPage>,
}

/// The length of a pager. A branching pager has no known length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageCount {
    Known(usize),
    Branching,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageSwipe {
    pub pager_identifier: String,
    pub from_page_identifier: String,
    pub from_page_index: usize,
    pub to_page_identifier: String,
    pub to_page_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PagerCompletion {
    pub pager_identifier: String,
    pub page_identifier: String,
    pub page_index: usize,
    pub page_count: PageCount,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewedPage {
    pub page_identifier: String,
    pub page_index: usize,
    pub display_time: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormInfo {
    /// `undefined` for a form without one. The report of its display leaves that out.
    pub identifier: String,
    /// `form` or `nps`.
    pub form_type: &'static str,
    pub response_type: Option<String>,
}

/// The answers of a submitted form.
#[derive(Debug, Clone, PartialEq)]
pub struct FormResult {
    pub form: FormInfo,
    /// The input that holds the rating of an NPS form.
    pub score_id: Option<String>,
    /// By input identifier. Holds only valid inputs that have an answer.
    pub answers: IndexMap<String, FormAnswer>,
    /// What the event says about some of `answers` beside their value, by
    /// input identifier.
    pub details: IndexMap<String, AnswerDetail>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FormAnswer {
    MultipleChoice(Vec<Value>),
    SingleChoice(Value),
    Score(Value),
    Toggle(bool),
    Text(String),
    /// Text whose input asks not to report it.
    RedactedText,
    Email(String),
    /// The validated number.
    Sms(String),
    Form(FormResult),
}

/// What a form result says about an answer beside its value.
#[derive(Debug, Clone, PartialEq)]
pub enum AnswerDetail {
    /// For a text whose input asks the app's model.
    Inferred(Inferred),
    /// For an address that the form registers. An address that is only
    /// collected has no detail.
    Registered(Registered),
}

/// What the app's model made of the text of one input.
#[derive(Debug, Clone, PartialEq)]
pub enum Inferred {
    /// Holds the part of the answer that the layout lets leave the device.
    /// `None` when it lets none.
    Success(Option<Value>),
    /// The model could not be used, or its answer did not fit.
    Failed,
}

/// The options that an address from a form is registered with.
#[derive(Debug, Clone, PartialEq)]
pub enum Registered {
    Email(EmailRegistration),
    Sms(SmsRegistration),
}

impl PageCount {
    fn to_json(self) -> Value {
        match self {
            Self::Known(count) => count.into(),
            Self::Branching => (-1).into(),
        }
    }
}

/// Seconds with three decimals, in a string, as Airship's backend expects.
fn seconds(duration: Duration) -> Value {
    format!("{:.3}", duration.as_secs_f64()).into()
}

fn with(mut body: Value, key: &str, value: Option<Value>) -> Value {
    if let Some(value) = value {
        body[key] = value;
    }
    body
}

/// An identifier in a report, which leaves out one that the layout does not have.
fn given(identifier: &str) -> Option<Value> {
    name::is_given(identifier).then(|| identifier.into())
}

impl Report {
    pub fn event_type(&self) -> &'static str {
        match self {
            Self::Displayed => "in_app_display",
            Self::Resolved { .. } => "in_app_resolution",
            Self::ButtonTapped(_) => "in_app_button_tap",
            Self::GesturePerformed(_) => "in_app_gesture",
            Self::PageActionRun(_) => "in_app_page_action",
            Self::PageViewed(_) => "in_app_page_view",
            Self::PageSwiped(_) => "in_app_page_swipe",
            Self::PagerCompleted(_) => "in_app_pager_completed",
            Self::PagerSummary { .. } => "in_app_pager_summary",
            Self::FormDisplayed(_) => "in_app_form_display",
            Self::FormSubmitted(_) => "in_app_form_result",
        }
    }

    pub fn body(&self) -> Value {
        let interaction = |key: &str, it: &Interaction| {
            let body = json!({ key: it.identifier });
            with(body, "reporting_metadata", it.reporting_metadata.clone())
        };
        match self {
            Self::Displayed => json!({}),
            Self::Resolved {
                resolution,
                display_time,
            } => {
                let mut body = resolution.to_json();
                body["display_time"] = seconds(*display_time);
                json!({ "resolution": body })
            }
            Self::ButtonTapped(it) => interaction("button_identifier", it),
            Self::GesturePerformed(it) => interaction("gesture_identifier", it),
            Self::PageActionRun(it) => interaction("action_identifier", it),
            Self::PageViewed(it) => json!({
                "pager_identifier": it.pager_identifier,
                "page_identifier": it.page_identifier,
                "page_index": it.page_index,
                "page_count": it.page_count.to_json(),
                "viewed_count": it.viewed_count,
                "completed": it.completed,
                "page_history": ViewedPage::list_to_json(&it.page_history),
            }),
            Self::PageSwiped(it) => {
                let body = json!({
                    "pager_identifier": it.pager_identifier,
                    "from_page_index": it.from_page_index,
                    "to_page_index": it.to_page_index,
                });
                let body = with(
                    body,
                    "from_page_identifier",
                    given(&it.from_page_identifier),
                );
                with(body, "to_page_identifier", given(&it.to_page_identifier))
            }
            Self::PagerCompleted(it) => json!({
                "pager_identifier": it.pager_identifier,
                "page_identifier": it.page_identifier,
                "page_index": it.page_index,
                "page_count": it.page_count.to_json(),
            }),
            Self::PagerSummary {
                pager_identifier,
                viewed_pages,
            } => json!({
                "pager_identifier": pager_identifier,
                "viewed_pages": ViewedPage::list_to_json(viewed_pages),
            }),
            Self::FormDisplayed(form) => {
                let body = json!({ "form_type": form.form_type });
                let body = with(body, "form_identifier", given(&form.identifier));
                let response_type = form.response_type.clone().map(Value::from);
                with(body, "form_response_type", response_type)
            }
            Self::FormSubmitted(result) => {
                json!({ "forms": { &result.form.identifier: result.to_json() } })
            }
        }
    }
}

impl Resolution {
    fn to_json(&self) -> Value {
        match self {
            Self::ButtonClick { button_identifier } => {
                json!({ "type": "button_click", "button_id": button_identifier })
            }
            Self::MessageClick => json!({ "type": "message_click" }),
            Self::UserDismissed => json!({ "type": "user_dismissed" }),
            Self::TimedOut => json!({ "type": "timed_out" }),
        }
    }
}

impl ViewedPage {
    fn list_to_json(pages: &[Self]) -> Value {
        let page = |it: &Self| {
            json!({
                "page_identifier": it.page_identifier,
                "page_index": it.page_index,
                "display_time": seconds(it.display_time),
            })
        };
        pages.iter().map(page).collect()
    }
}

impl FormResult {
    pub(crate) fn to_json(&self) -> Value {
        let mut body = json!({ "type": self.form.form_type });
        body = with(
            body,
            "response_type",
            self.form.response_type.clone().map(Value::from),
        );
        body = with(body, "score_id", self.score_id.clone().map(Value::from));
        let children: Map<_, _> = self
            .answers
            .iter()
            .map(|(id, answer)| {
                let mut child = answer.to_json();
                match self.details.get(id) {
                    Some(AnswerDetail::Inferred(it)) => child["ai_inference"] = it.to_json(),
                    Some(AnswerDetail::Registered(it)) => child["registration"] = it.to_json(),
                    None => {}
                }
                (id.clone(), child)
            })
            .collect();
        with(body, "children", Some(children.into()))
    }
}

impl FormAnswer {
    pub(crate) fn to_json(&self) -> Value {
        let (kind, value) = match self {
            Self::MultipleChoice(values) => ("multiple_choice", values.clone().into()),
            Self::SingleChoice(value) => ("single_choice", value.clone()),
            Self::Score(value) => ("score", value.clone()),
            Self::Toggle(on) => ("toggle", (*on).into()),
            Self::Text(text) => ("text_input", text.as_str().into()),
            Self::RedactedText => {
                return json!({
                    "type": "text_input",
                    "value": "REDACTED",
                    "is_redacted": true,
                });
            }
            Self::Email(address) => ("email_input", address.as_str().into()),
            Self::Sms(number) => ("sms_input", number.as_str().into()),
            Self::Form(result) => return result.to_json(),
        };
        json!({ "type": kind, "value": value })
    }
}

impl Inferred {
    fn to_json(&self) -> Value {
        match self {
            Self::Success(output) => with(json!({ "result": "success" }), "output", output.clone()),
            Self::Failed => json!({ "result": "failed" }),
        }
    }
}

impl Registered {
    /// In the words of the layout, as the Web SDK and Android report it.
    fn to_json(&self) -> Value {
        match self {
            Self::Email(options) => json!(options),
            Self::Sms(options) => json!(options),
        }
    }
}

/// Where in the scene something happened. Goes into the `context` of the
/// event, next to what the sender adds.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LayoutContext {
    /// Not part of [`LayoutContext::to_json`].
    pub cause: Cause,
    pub pager: Option<PagerContext>,
    /// Set when a tap on this button is the cause. Not part of [`LayoutContext::to_json`],
    /// because the web SDK does not send it.
    pub button_identifier: Option<String>,
    pub form: Option<FormContext>,
}

/// What set something off. All that follows from an event has the cause of
/// that event, also when it takes a state trigger or a new page to get there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cause {
    /// A click, a key, a gesture, or an answer that the user gave.
    User,
    /// The scene came up, time went by, or something finished loading.
    #[default]
    Scene,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PagerContext {
    pub identifier: String,
    pub page_identifier: String,
    pub page_index: usize,
    pub completed: bool,
    /// How often the current page has been shown.
    pub count: usize,
    /// The pages before the current one.
    pub page_history: Vec<ViewedPage>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FormContext {
    pub form: FormInfo,
    pub is_submitted: bool,
}

impl LayoutContext {
    pub fn to_json(&self) -> Map<String, Value> {
        let mut context = Map::new();
        if let Some(pager) = &self.pager {
            context.insert(
                "pager".into(),
                json!({
                    "identifier": pager.identifier,
                    "page_identifier": pager.page_identifier,
                    "page_index": pager.page_index,
                    "completed": pager.completed,
                    "count": pager.count,
                    "page_history": ViewedPage::list_to_json(&pager.page_history),
                }),
            );
        }
        if let Some(FormContext { form, is_submitted }) = &self.form {
            let body = json!({
                "identifier": form.identifier,
                "submitted": is_submitted,
                "type": form.form_type,
            });
            let response_type = form.response_type.clone().map(Value::from);
            context.insert("form".into(), with(body, "response_type", response_type));
        }
        context
    }
}
