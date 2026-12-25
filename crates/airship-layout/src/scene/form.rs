//! Form status, validation and submission. When a form or a field changes its
//! status, and which signals that runs, follows what Web SDK 2.25.2 does.

use std::time::Duration;

use indexmap::IndexMap;
use serde_json::{Value, json};

use super::SceneState;
use super::field::{Field, FieldStatus, Input};
use super::outcome::{Origin, PendingTap};
use super::protocol::{AttributeChange, ChannelRegistration, SceneEffect};
use crate::model::{
    EnableBehavior, FormController, FormKind, NodeId, RegistrationOverrides, ValidationMode,
};
use crate::report::{
    AnswerDetail, Cause, FormAnswer, FormContext, FormInfo, FormResult, Registered, Report,
};

#[derive(Debug, Clone)]
pub(super) struct Form {
    pub node: NodeId,
    pub parent: Option<usize>,
    identifier: String,
    kind: FormKind,
    response_type: Option<String>,
    pub is_child: bool,
    pub mode: ValidationMode,
    enable_behaviors: Vec<EnableBehavior>,
    overrides: RegistrationOverrides,
    pub status: FormStatus,
    /// The fields that count at the moment. See `is_active`.
    pub active: Vec<usize>,
    /// When the validation in progress began.
    asked_at: Duration,
    /// The taps that go on once the form is valid.
    waiting: Vec<PendingTap>,
    pub is_display_reported: bool,
}

/// Who reads a form result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reader {
    /// Airship, in the event of the submission. As on Android, only this
    /// result has details.
    Airship,
    /// The views of a parent form, in their state.
    Views,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormStatus {
    /// Something changed since the last validation.
    PendingValidation,
    Validating,
    Valid,
    Invalid,
    /// A check could not be carried out.
    Error,
    Submitted,
}

/// A validation takes this long after the last answer to it is there. Layouts
/// may show that they are busy meanwhile.
const VALIDATION_TIME: Duration = Duration::from_secs(1);

impl FormStatus {
    /// `$forms.current.status.type`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PendingValidation => "pending_validation",
            Self::Validating => "validating",
            Self::Valid => "valid",
            Self::Invalid => "invalid",
            Self::Error => "error",
            Self::Submitted => "submitted",
        }
    }
}

impl Form {
    pub fn new(node: NodeId, controller: &FormController, parent: Option<usize>) -> Self {
        Self {
            node,
            parent,
            identifier: controller.identifier.clone(),
            kind: controller.kind.clone(),
            response_type: controller.response_type.clone(),
            is_child: controller.is_child() && parent.is_some(),
            mode: controller.validation_mode,
            enable_behaviors: controller.enable_behaviors.clone(),
            overrides: controller.registration_overrides.clone(),
            status: FormStatus::PendingValidation,
            active: Vec::new(),
            asked_at: Duration::ZERO,
            waiting: Vec::new(),
            is_display_reported: false,
        }
    }

    /// How events name the form. The Web SDK goes by the response type alone,
    /// whatever the type of the view is.
    pub fn info(&self) -> FormInfo {
        FormInfo {
            identifier: self.identifier.clone(),
            form_type: match self.response_type.as_deref() {
                Some("nps") => "nps",
                _ => "form",
            },
            response_type: self.response_type.clone(),
        }
    }

    /// An immediate form validates itself while the user types. Any other
    /// change takes the last validation back, with the taps that wait for it.
    pub fn input_changed(&mut self, is_text: bool, now: Duration) {
        if is_text && self.mode == ValidationMode::Immediate {
            self.status = FormStatus::Validating;
            self.asked_at = now;
        } else {
            self.status = FormStatus::PendingValidation;
            self.waiting.clear();
        }
    }
}

impl SceneState {
    /// Whether a field counts. Fields on pages that the user has not reached
    /// do not, and neither do child forms before they are submitted.
    fn is_active(&self, index: usize) -> bool {
        let field = &self.fields[index];
        if let Input::ChildForm(form) = field.input
            && self.forms[form].status != FormStatus::Submitted
        {
            return false;
        }
        match (field.scope.pager, field.scope.page) {
            (Some(pager), Some(page)) => self.pagers[pager].has_reached(page),
            _ => true,
        }
    }

    pub(super) fn is_submitted(&self, form: usize) -> bool {
        let it = &self.forms[form];
        it.status == FormStatus::Submitted || it.parent.is_some_and(|it| self.is_submitted(it))
    }

    pub(super) fn is_form_enabled(&self, form: usize) -> bool {
        let it = &self.forms[form];
        it.status != FormStatus::Submitted
            && self.allows(&it.enable_behaviors, it.node)
            && it.parent.is_none_or(|it| self.is_form_enabled(it))
    }

    /// Whether every behaviour lets the view `node` be used.
    pub(super) fn allows(&self, behaviors: &[EnableBehavior], node: NodeId) -> bool {
        let scope = self.origin(node).scope;
        behaviors.iter().all(|behavior| match behavior {
            EnableBehavior::FormValidation => {
                scope.form.is_none_or(|it| self.allows_validated_views(it))
            }
            EnableBehavior::FormSubmission => scope.form.is_none_or(|it| !self.is_submitted(it)),
            EnableBehavior::PagerNext => scope.pager.is_none_or(|it| self.pagers[it].has_next()),
            EnableBehavior::PagerPrevious => {
                scope.pager.is_none_or(|it| self.pagers[it].has_previous())
            }
        })
    }

    /// Whether the form lets a `form_validation` view be used. An immediate
    /// form goes by the answers that it cannot do without, as they are now.
    fn allows_validated_views(&self, form: usize) -> bool {
        let it = &self.forms[form];
        let mut fields = it.active.iter().map(|it| &self.fields[*it]);
        !self.is_submitted(form)
            && match it.mode {
                ValidationMode::OnDemand => {
                    !matches!(it.status, FormStatus::Invalid | FormStatus::Validating)
                }
                ValidationMode::Immediate => {
                    !fields.any(|it| it.validation.required && it.is_wrong())
                }
            }
    }

    /// Brings every form up to date with its fields and with the clock.
    pub(super) fn refresh_forms(&mut self) -> bool {
        let mut has_changed = false;
        // Children come after their parents in the list.
        for form in (0..self.forms.len()).rev() {
            // What a child form handed in is part of its parent's answers, so
            // it stays when the user turns the page.
            if self.forms[form].parent.is_none() || !self.is_submitted(form) {
                has_changed |= self.refresh_active(form);
            }
            if self.is_submitted(form) {
                continue;
            }
            let is_due = |at: Option<Duration>| at.is_some_and(|at| at <= self.clock);
            if is_due(self.next_retry(form)) {
                self.start_validation(form);
                has_changed = true;
            } else if is_due(self.verdict_at(form)) {
                self.end_validation(form);
                has_changed = true;
            }
        }
        has_changed
    }

    /// Works out which fields count. One that joins a form after its
    /// validation learns the verdict at once.
    fn refresh_active(&mut self, form: usize) -> bool {
        let active: Vec<_> = (0..self.fields.len())
            .filter(|it| self.fields[*it].scope.form == Some(form) && self.is_active(*it))
            .collect();
        if self.forms[form].active == active {
            return false;
        }
        let before = std::mem::replace(&mut self.forms[form].active, active.clone());
        if matches!(
            self.forms[form].status,
            FormStatus::Valid | FormStatus::Invalid | FormStatus::Error
        ) {
            for field in active.into_iter().filter(|it| !before.contains(it)) {
                self.run_verdict_signal(field);
            }
        }
        true
    }

    /// When the validation in progress ends. `None` while a field is still
    /// being checked, and when there is no validation.
    pub(super) fn verdict_at(&self, form: usize) -> Option<Duration> {
        let it = &self.forms[form];
        if it.status != FormStatus::Validating || self.is_submitted(form) {
            return None;
        }
        let mut settled_at = Duration::ZERO;
        for field in it.active.iter().map(|it| &self.fields[*it]) {
            if field.status() == FieldStatus::Validating {
                return None;
            }
            settled_at = settled_at.max(field.settled_at);
        }
        Some(match it.mode {
            ValidationMode::OnDemand => it.asked_at.max(settled_at).saturating_add(VALIDATION_TIME),
            ValidationMode::Immediate => {
                it.asked_at.saturating_add(VALIDATION_TIME).max(settled_at)
            }
        })
    }

    /// When an immediate form repeats the checks that failed.
    pub(super) fn next_retry(&self, form: usize) -> Option<Duration> {
        let it = &self.forms[form];
        let repeats = it.mode == ValidationMode::Immediate
            && it.status == FormStatus::Error
            && !self.is_submitted(form);
        let retries = it
            .active
            .iter()
            .filter_map(|it| self.fields[*it].next_retry());
        retries.min().filter(|_| repeats)
    }

    /// Goes on with `tap` once the form is valid. A form that is known to be
    /// wrong drops it.
    pub(super) fn validate_for(&mut self, form: usize, tap: PendingTap) {
        match self.form_status_of(form) {
            FormStatus::Valid => return self.finish_taps(form, vec![tap]),
            FormStatus::Invalid | FormStatus::Submitted => return,
            FormStatus::Validating => {}
            FormStatus::PendingValidation | FormStatus::Error => {
                if self.forms[form].active.is_empty() {
                    return;
                }
                self.start_validation(form);
            }
        }
        for field in self.forms[form].active.clone() {
            self.fields[field].hasten_inference(self.clock);
        }
        let waiting = &mut self.forms[form].waiting;
        if waiting.iter().all(|it| it.node != tap.node) {
            waiting.push(tap);
        }
    }

    fn start_validation(&mut self, form: usize) {
        self.forms[form].status = FormStatus::Validating;
        self.forms[form].asked_at = self.clock;
        for field in self.forms[form].active.clone() {
            self.fields[field].repeat_check(self.clock);
        }
    }

    fn end_validation(&mut self, form: usize) {
        let active = self.forms[form].active.clone();
        let mut fields = active.iter().map(|it| &self.fields[*it]);
        let status = if active.is_empty() {
            FormStatus::PendingValidation
        } else if fields.clone().any(Field::is_wrong) {
            FormStatus::Invalid
        } else if fields.any(|it| it.status() == FieldStatus::Error) {
            FormStatus::Error
        } else {
            FormStatus::Valid
        };
        self.forms[form].status = status;
        for field in active {
            self.run_verdict_signal(field);
        }
        let waiting = std::mem::take(&mut self.forms[form].waiting);
        if status == FormStatus::Valid && !waiting.is_empty() {
            // A tap that waited for the check of its form is still a tap.
            self.cause = Cause::User;
            self.finish_taps(form, waiting);
        }
    }

    /// Runs `on_valid` or `on_error` of a field whose form was validated. A
    /// toggle has neither on the web.
    fn run_verdict_signal(&mut self, field: usize) {
        let field = &self.fields[field];
        let (Some(node), Some(form)) = (field.node, field.scope.form) else {
            return;
        };
        if matches!(field.input, Input::Toggle { .. }) {
            return;
        }
        let was_asked_for =
            || field.validation.required && self.forms[form].mode == ValidationMode::OnDemand;
        let outcomes = match field.status() {
            FieldStatus::Valid => &field.validation.on_valid,
            FieldStatus::Invalid | FieldStatus::Error => &field.validation.on_error,
            FieldStatus::Pending if was_asked_for() => &field.validation.on_error,
            FieldStatus::Pending | FieldStatus::Validating => return,
        };
        self.enqueue(&outcomes.clone(), &self.origin(node));
    }

    /// Hands in the answers of a form that is valid.
    pub(super) fn submit_form(&mut self, form: usize, origin: &Origin) {
        let result = self.report_of(form);
        self.forms[form].status = FormStatus::Submitted;
        if self.forms[form].is_child {
            // The parent picks the answers up when it is submitted itself.
            return;
        }
        let mut attributes = Vec::new();
        let mut channels = Vec::new();
        self.collect(form, &mut attributes, &mut channels);
        if let Some(result) = result {
            self.report(Report::FormSubmitted(result), origin);
        }
        if !attributes.is_empty() {
            self.effects.push(SceneEffect::SetAttributes(attributes));
        }
        if !channels.is_empty() {
            self.effects.push(SceneEffect::RegisterChannels(channels));
        }
    }

    /// What Airship is told about a form that reports by itself. The Web SDK
    /// knows two kinds of report, and has none for an NPS form that names no
    /// score.
    fn report_of(&self, form: usize) -> Option<FormResult> {
        let mut result = self.form_result(form, Reader::Airship);
        result.form = self.forms[form].info();
        if result.form.form_type == "nps" {
            return result.score_id.is_some().then_some(result);
        }
        result.form.response_type = Some("user_feedback".into());
        result.score_id = None;
        Some(result)
    }

    /// The answers that count and are right.
    fn valid_fields(&self, form: usize) -> impl Iterator<Item = &Field> {
        let active = self.forms[form].active.iter().map(|it| &self.fields[*it]);
        active.filter(|it| it.status() == FieldStatus::Valid)
    }

    fn form_result(&self, form: usize, reader: Reader) -> FormResult {
        let it = &self.forms[form];
        let mut entries = IndexMap::new();
        for field in self.valid_fields(form) {
            let answer = match field.input {
                Input::ChildForm(child) => Some(FormAnswer::Form(self.form_result(child, reader))),
                _ => field.answer(),
            };
            let Some(answer) = answer else { continue };
            let detail = match reader {
                Reader::Airship => self.detail(it, field),
                Reader::Views => None,
            };
            field.enter(&mut entries, (answer, detail));
        }
        let (mut answers, mut details) = (IndexMap::new(), IndexMap::new());
        for (identifier, (answer, detail)) in entries {
            details.extend(detail.map(|it| (identifier.clone(), it)));
            answers.insert(identifier, answer);
        }
        FormResult {
            form: FormInfo {
                form_type: it.kind.as_str(),
                ..it.info()
            },
            score_id: it.kind.score_id().map(str::to_owned),
            answers,
            details,
        }
    }

    fn detail(&self, form: &Form, field: &Field) -> Option<AnswerDetail> {
        let inferred = field.inferred().map(AnswerDetail::Inferred);
        inferred.or_else(|| self.registered(form, field).map(AnswerDetail::Registered))
    }

    /// The options that the address of a field is registered with. `None` for
    /// a field without an address, and for an address that is only collected.
    fn registered(&self, form: &Form, field: &Field) -> Option<Registered> {
        match &field.input {
            Input::Email { registration, .. } => {
                let state = self.context(form.node);
                form.overrides
                    .resolve_email(&field.identifier, registration.as_ref(), state)
                    .map(Registered::Email)
            }
            input @ Input::Sms { .. } => {
                let sender = input.locale()?.registration.clone();
                sender.map(Registered::Sms)
            }
            _ => None,
        }
    }

    fn collect(
        &self,
        form: usize,
        attributes: &mut Vec<AttributeChange>,
        channels: &mut Vec<ChannelRegistration>,
    ) {
        let it = &self.forms[form];
        for field in self.valid_fields(form) {
            if let Input::ChildForm(child) = field.input {
                self.collect(child, attributes, channels);
                continue;
            }
            let name = &field.attribute_name;
            if (name.channel.is_some() || name.contact.is_some())
                && let Some(value) = field.attribute()
            {
                attributes.push(AttributeChange {
                    name: name.clone(),
                    value,
                });
            }
            match (field.answer(), self.registered(it, field)) {
                (Some(FormAnswer::Email(address)), Some(Registered::Email(options))) => {
                    channels.push(ChannelRegistration::Email { address, options });
                }
                (Some(FormAnswer::Sms(address)), Some(Registered::Sms(options))) => {
                    channels.push(ChannelRegistration::Sms { address, options });
                }
                _ => {}
            }
        }
    }

    pub(super) fn report_form_display(&mut self, form: usize) {
        self.forms[form].is_display_reported = true;
        self.latest_form = Some(form);
        let origin = self.origin(self.forms[form].node);
        self.report(Report::FormDisplayed(self.forms[form].info()), &origin);
    }

    /// The form that events from inside `form` name. A child form is only an
    /// answer of the form around it.
    pub(super) fn reporting_form(&self, form: usize) -> usize {
        let it = &self.forms[form];
        match it.parent {
            Some(parent) if it.is_child => self.reporting_form(parent),
            _ => form,
        }
    }

    pub(super) fn form_context(&self, form: usize) -> FormContext {
        FormContext {
            form: self.forms[form].info(),
            is_submitted: self.is_submitted(form),
        }
    }

    pub(super) fn form_status_of(&self, form: usize) -> FormStatus {
        if self.is_submitted(form) {
            FormStatus::Submitted
        } else {
            self.forms[form].status
        }
    }

    /// `$forms.current`. The first form speaks for views outside all forms.
    pub(super) fn form_payload(&self, form: Option<usize>) -> Value {
        let index = form.unwrap_or(0);
        let Some(form) = self.forms.get(index) else {
            return json!({
                "data": { "children": {} },
                "status": { "type": FormStatus::PendingValidation.as_str() },
            });
        };
        let mut children = IndexMap::new();
        for field in form.active.iter().map(|it| &self.fields[*it]) {
            let mut payload = field.payload();
            if let Input::ChildForm(child) = field.input {
                let mut result = self.form_result(child, Reader::Views).to_json();
                payload["value"] = json!({ "children": result["children"].take() });
                if self.forms[child].kind.score_id().is_some() {
                    payload["type"] = "nps_form".into();
                }
            }
            field.enter(&mut children, payload);
        }
        let mut data = json!({ "type": form.kind.as_str(), "children": children });
        if let Some(score_id) = form.kind.score_id() {
            data["score_id"] = score_id.into();
        }
        json!({ "data": data, "status": { "type": self.form_status_of(index).as_str() } })
    }
}
