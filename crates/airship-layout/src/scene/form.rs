//! Form status, validation and submission. The rules for the status follow the
//! Airship Android SDK (Apache-2.0).

use indexmap::IndexMap;
use serde_json::{Value, json};

use super::SceneState;
use super::field::{Check, Field, FieldStatus, Input, Signal};
use super::outcome::{Origin, PendingTap};
use super::protocol::{AttributeChange, ChannelRegistration, SceneEffect, ValidationRequestId};
use crate::model::{
    EnableBehavior, FormController, FormKind, NodeId, RegistrationOverrides, ValidationMode,
};
use crate::report::{
    AnswerDetail, FormAnswer, FormContext, FormInfo, FormResult, Registered, Report,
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
    /// The button that asked for the validation in progress.
    waiting: Option<PendingTap>,
    /// A field changed since the status was worked out.
    is_stale: bool,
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
            is_child: controller.is_child(),
            mode: controller.validation_mode,
            enable_behaviors: controller.enable_behaviors.clone(),
            overrides: controller.registration_overrides.clone(),
            status: unchecked(controller.validation_mode),
            active: Vec::new(),
            waiting: None,
            is_stale: true,
            is_display_reported: false,
        }
    }

    pub fn info(&self) -> FormInfo {
        FormInfo {
            identifier: self.identifier.clone(),
            // Web SDK 2.25.2 goes by this alone, whatever the type of the view is.
            form_type: match self.response_type.as_deref() {
                Some("nps") => "nps",
                _ => "form",
            },
            response_type: self.response_type.clone(),
        }
    }

    fn score_id(&self) -> Option<String> {
        match &self.kind {
            FormKind::Nps { score_id } => Some(score_id.clone()),
            FormKind::Form => None,
        }
    }

    /// Drops a validation in progress, and the tap that asked for it.
    pub fn input_changed(&mut self) {
        if self.status == FormStatus::Validating {
            self.status = FormStatus::PendingValidation;
            self.waiting = None;
        }
        self.is_stale = true;
    }

    pub fn is_waiting_for(&self, node: NodeId) -> bool {
        self.waiting.as_ref().is_some_and(|it| it.node == node)
    }

    /// Whether a button waits for the validation in progress.
    pub fn is_awaited(&self) -> bool {
        self.waiting.is_some()
    }

    /// Whether the status lets a `form_validation` view be used.
    fn allows_validated_views(&self) -> bool {
        match self.status {
            FormStatus::Valid | FormStatus::Error => true,
            FormStatus::PendingValidation => self.mode == ValidationMode::OnDemand,
            FormStatus::Invalid | FormStatus::Validating | FormStatus::Submitted => false,
        }
    }
}

/// The status of a form that has not been validated.
fn unchecked(mode: ValidationMode) -> FormStatus {
    match mode {
        ValidationMode::Immediate => FormStatus::Invalid,
        ValidationMode::OnDemand => FormStatus::PendingValidation,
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
        let takes_input = match it.status {
            FormStatus::Validating => it.mode == ValidationMode::Immediate,
            FormStatus::Submitted => false,
            _ => true,
        };
        takes_input
            && self.allows(&it.enable_behaviors, it.node)
            && it.parent.is_none_or(|it| self.is_form_enabled(it))
    }

    /// Whether every behaviour lets the view `node` be used.
    pub(super) fn allows(&self, behaviors: &[EnableBehavior], node: NodeId) -> bool {
        let scope = self.origin(node).scope;
        behaviors.iter().all(|behavior| match behavior {
            EnableBehavior::FormValidation => scope
                .form
                .is_none_or(|it| self.forms[it].allows_validated_views()),
            EnableBehavior::FormSubmission => scope.form.is_none_or(|it| !self.is_submitted(it)),
            EnableBehavior::PagerNext => scope.pager.is_none_or(|it| self.pagers[it].has_next()),
            EnableBehavior::PagerPrevious => {
                scope.pager.is_none_or(|it| self.pagers[it].has_previous())
            }
        })
    }

    /// Brings the status of every form up to date with its fields and with
    /// the host's checks.
    pub(super) fn refresh_forms(&mut self) -> bool {
        let mut has_changed = false;
        // Children come after their parents in the list.
        for form in (0..self.forms.len()).rev() {
            if self.is_submitted(form) {
                continue;
            }
            let active: Vec<_> = (0..self.fields.len())
                .filter(|it| self.fields[*it].scope.form == Some(form) && self.is_active(*it))
                .collect();
            if self.forms[form].active != active {
                self.forms[form].active = active;
                self.forms[form].is_stale = true;
            }
            if std::mem::take(&mut self.forms[form].is_stale) {
                self.forms[form].status = self.derived_status(form);
                has_changed = true;
            }
            has_changed |= self.continue_validation(form);
            has_changed |= self.run_field_signals(form);
        }
        has_changed
    }

    fn derived_status(&self, form: usize) -> FormStatus {
        let it = &self.forms[form];
        if matches!(it.status, FormStatus::Validating | FormStatus::Submitted) {
            return it.status;
        }
        if it.active.is_empty() {
            return unchecked(it.mode);
        }
        let has = |status| {
            it.active
                .iter()
                .any(|field| self.fields[*field].status == status)
        };
        // On demand, an input that is known to be wrong outweighs one that is
        // not checked yet. An immediate form checks the latter right away.
        if it.mode == ValidationMode::OnDemand && has(FieldStatus::Invalid) {
            FormStatus::Invalid
        } else if has(FieldStatus::Pending) {
            FormStatus::PendingValidation
        } else if has(FieldStatus::Invalid) {
            FormStatus::Invalid
        } else if it.status == FormStatus::PendingValidation {
            FormStatus::PendingValidation
        } else if has(FieldStatus::Error) {
            FormStatus::Error
        } else {
            FormStatus::Valid
        }
    }

    /// Validates `form` and then goes on with `tap` if it is valid.
    pub(super) fn validate_for(&mut self, form: usize, tap: PendingTap) {
        if self.is_submitted(form) {
            return;
        }
        self.start_validation(form);
        self.forms[form].waiting = Some(tap);
    }

    fn start_validation(&mut self, form: usize) {
        self.forms[form].status = FormStatus::Validating;
        for field in self.forms[form].active.clone() {
            if matches!(self.fields[field].check, Check::Failed { .. }) {
                self.fields[field].schedule_check(self.clock, false);
            }
        }
    }

    fn continue_validation(&mut self, form: usize) -> bool {
        let now = self.clock;
        let it = &self.forms[form];
        let is_due = match it.status {
            FormStatus::PendingValidation => true,
            FormStatus::Error => it
                .active
                .iter()
                .any(|it| self.fields[*it].is_retry_due(now)),
            _ => false,
        };
        let starts = it.mode == ValidationMode::Immediate && is_due;
        if starts {
            self.start_validation(form);
        }
        if self.forms[form].status != FormStatus::Validating {
            return false;
        }

        let is_urgent = self.forms[form].waiting.is_some();
        let active = self.forms[form].active.clone();
        for index in &active {
            let field = &mut self.fields[*index];
            if field.verdict().is_some() {
                continue;
            }
            field.schedule_check(now, is_urgent);
            let request = ValidationRequestId(self.next_request);
            if let Some(input) = field.take_due_check(now, request) {
                self.next_request += 1;
                self.effects
                    .push(SceneEffect::ValidateInput { request, input });
            }
        }
        let verdicts: Option<Vec<_>> = active.iter().map(|it| self.fields[*it].verdict()).collect();
        let Some(verdicts) = verdicts else {
            return starts;
        };

        for (field, verdict) in active.iter().zip(&verdicts) {
            self.fields[*field].status = *verdict;
        }
        let status = if verdicts.is_empty() || verdicts.contains(&FieldStatus::Invalid) {
            FormStatus::Invalid
        } else if verdicts.contains(&FieldStatus::Error) {
            FormStatus::Error
        } else {
            FormStatus::Valid
        };
        self.forms[form].status = status;
        if let Some(tap) = self.forms[form].waiting.take()
            && status == FormStatus::Valid
        {
            self.finish_tap(tap);
        }
        true
    }

    /// Runs `on_edit`, `on_valid` and `on_error` when a field moves between
    /// those.
    fn run_field_signals(&mut self, form: usize) -> bool {
        let mut has_changed = false;
        let Form { status, mode, .. } = self.forms[form];
        let is_on_demand = mode == ValidationMode::OnDemand;
        for index in self.forms[form].active.clone() {
            let field = &self.fields[index];
            // Choices only point out errors in forms that validate on demand.
            let (Some(node), true) = (field.node, is_on_demand || field.input.text().is_some())
            else {
                continue;
            };
            let is_checked = matches!(
                status,
                FormStatus::Valid | FormStatus::Invalid | FormStatus::Error
            );
            let signal = match field.status {
                FieldStatus::Valid if is_checked => Some(Signal::Valid),
                FieldStatus::Invalid if is_checked => {
                    (field.is_edited || is_on_demand).then_some(Signal::Error)
                }
                FieldStatus::Pending => field.is_edited.then_some(Signal::Edit),
                _ => None,
            };
            if signal.is_none() || signal == field.signal {
                continue;
            }
            let outcomes = match signal {
                Some(Signal::Edit) => field.validation.on_edit.clone(),
                Some(Signal::Valid) => field.validation.on_valid.clone(),
                _ => field.validation.on_error.clone(),
            };
            self.fields[index].signal = signal;
            self.enqueue(&outcomes, &self.origin(node));
            has_changed = true;
        }
        has_changed
    }

    /// Hands in the answers of a form that is valid.
    pub(super) fn submit_form(&mut self, form: usize, origin: &Origin) {
        let result = self.form_result(form, Reader::Airship);
        self.forms[form].status = FormStatus::Submitted;
        if self.forms[form].is_child {
            // The parent picks the answers up when it is submitted itself.
            return;
        }
        let mut attributes = Vec::new();
        let mut channels = Vec::new();
        self.collect(form, &mut attributes, &mut channels);
        // An NPS form that names no score has no event on web.
        if result.form.form_type != "nps" || result.score_id.is_some() {
            self.report(Report::FormSubmitted(result), origin);
        }
        if !attributes.is_empty() {
            self.effects.push(SceneEffect::SetAttributes(attributes));
        }
        if !channels.is_empty() {
            self.effects.push(SceneEffect::RegisterChannels(channels));
        }
    }

    fn form_result(&self, form: usize, reader: Reader) -> FormResult {
        let it = &self.forms[form];
        let info = it.info();
        let mut entries = IndexMap::new();
        for field in it.active.iter().map(|it| &self.fields[*it]) {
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
            score_id: it.score_id().filter(|_| info.form_type == "nps"),
            form: info,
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
        for field in it.active.iter().map(|it| &self.fields[*it]) {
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
            let child_form = match field.input {
                Input::ChildForm(child) => Some(self.form_result(child, Reader::Views).to_json()),
                _ => None,
            };
            let result = child_form
                .clone()
                .or_else(|| field.answer().map(|it| it.to_json()));
            let mut payload = child_form.unwrap_or_else(|| field.input.payload());
            payload["status"] = field_status_payload(field.status, result);
            if let Some(ai) = field.inference_payload() {
                payload["status"]["ai"] = ai;
            }
            field.enter(&mut children, payload);
        }
        let mut data = json!({ "type": form.kind.as_str(), "children": children });
        if let Some(score_id) = form.score_id() {
            data["score_id"] = score_id.into();
        }
        json!({ "data": data, "status": { "type": self.form_status_of(index).as_str() } })
    }
}

fn field_status_payload(status: FieldStatus, result: Option<Value>) -> Value {
    let kind = match status {
        FieldStatus::Pending => "pending",
        FieldStatus::Valid => "valid",
        FieldStatus::Invalid => "invalid",
        FieldStatus::Error => "error",
    };
    match result {
        Some(result) if status == FieldStatus::Valid => json!({ "type": kind, "result": result }),
        _ => json!({ "type": kind }),
    }
}
