//! Form status, validation and submission. When a form or a field changes its
//! status, and which signals that runs, follows what Web SDK 2.25.2 does.

use std::time::Duration;

use indexmap::IndexMap;
use serde_json::{Value, json};

use super::field::{Field, FieldStatus, Input};
use super::outcome::{Origin, PendingTap};
use super::protocol::{AttributeChange, ChannelRegistration, SceneEffect};
use super::tree::Scope;
use super::{Life, SceneState};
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
    overrides: RegistrationOverrides,
    pub status: FormStatus,
    /// The fields that count at the moment. See `is_active`.
    pub active: Vec<usize>,
    /// Those of them that are not switched off. Only these run the signals of a
    /// validation.
    listening: Vec<usize>,
    /// When the second of the validation in progress began, see `restart_validations`.
    asked_at: Duration,
    /// The taps that go on once the form is valid.
    waiting: Vec<PendingTap>,
    /// Whether it is switched on and has a field. Airship hears of it each time
    /// that this comes true.
    is_displayed: bool,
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
            overrides: controller.registration_overrides.clone(),
            status: FormStatus::PendingValidation,
            active: Vec::new(),
            listening: Vec::new(),
            asked_at: Duration::ZERO,
            waiting: Vec::new(),
            is_displayed: false,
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
    /// Whether a field counts. Fields that were never switched on and fields on
    /// pages that the user has not reached do not, and neither do child forms
    /// before they are submitted.
    fn is_active(&self, index: usize) -> bool {
        let field = &self.fields[index];
        let is_there = match field.input {
            Input::ChildForm(form) => self.forms[form].status == FormStatus::Submitted,
            _ => field.has_joined,
        };
        is_there && self.has_reached(field.scope)
    }

    /// Whether every pager around has come to the page that `scope` is on. The
    /// first page of a pager is of no use to a user who has yet to come to the
    /// page that holds the pager.
    fn has_reached(&self, scope: Scope) -> bool {
        scope.pager.is_none_or(|it| {
            let pager = &self.pagers[it];
            scope.page.is_none_or(|it| pager.has_reached(it)) && self.has_reached(pager.outer)
        })
    }

    /// Whether the view of a field is switched on. A child form has none.
    fn is_field_built(&self, index: usize) -> bool {
        self.fields[index].node.is_some_and(|it| self.is_built(it))
    }

    /// Lets every form find its fields anew, as long as the scene was never on
    /// screen. What is switched on only until the host has described itself was
    /// seen by nobody.
    pub(super) fn forget_unseen_fields(&mut self) {
        if self.first_displayed_at.is_some() {
            return;
        }
        for field in &mut self.fields {
            field.has_joined = false;
        }
        for form in &mut self.forms {
            form.active.clear();
        }
    }

    /// Whether the form itself was handed in. The forms around it and inside it
    /// go their own way, so each of them can still be answered and sent.
    pub(super) fn is_submitted(&self, form: usize) -> bool {
        self.forms[form].status == FormStatus::Submitted
    }

    /// Whether every behaviour lets the view `node` be used.
    pub(super) fn allows(&self, behaviors: &[EnableBehavior], node: NodeId) -> bool {
        let scope = self.origin(node).scope;
        behaviors.iter().all(|behavior| match behavior {
            EnableBehavior::FormValidation => {
                scope.form.is_none_or(|it| self.allows_validated_views(it))
            }
            EnableBehavior::FormSubmission => scope.form.is_none_or(|it| !self.is_submitted(it)),
            EnableBehavior::PagerNext => scope.pager.is_some_and(|it| self.pagers[it].has_next()),
            EnableBehavior::PagerPrevious => {
                scope.pager.is_some_and(|it| self.pagers[it].has_previous())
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
        for field in 0..self.fields.len() {
            self.fields[field].has_joined |= self.is_field_built(field);
        }
        let mut has_changed = false;
        for form in self.forms_from_the_inside() {
            // What a child form handed in is part of its parent's answers, so
            // it stays when the user turns the page.
            if !self.forms[form].is_child || !self.is_submitted(form) {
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

    /// The forms in the order of the layout, but each after those inside it.
    fn forms_from_the_inside(&self) -> Vec<usize> {
        fn add(forms: &[Form], parent: Option<usize>, order: &mut Vec<usize>) {
            for (index, _) in forms.iter().enumerate().filter(|it| it.1.parent == parent) {
                add(forms, Some(index), order);
                order.push(index);
            }
        }
        let mut order = Vec::with_capacity(self.forms.len());
        add(&self.forms, None, &mut order);
        order
    }

    /// Works out which fields count. One that joins a form after its
    /// validation, or comes back to it, learns the verdict at once.
    fn refresh_active(&mut self, form: usize) -> bool {
        let active: Vec<_> = (0..self.fields.len())
            .filter(|it| self.fields[*it].scope.form == Some(form) && self.is_active(*it))
            .collect();
        let mut listening = active.clone();
        listening.retain(|it| self.is_field_built(*it));
        let it = &mut self.forms[form];
        let has_changed = it.active != active;
        it.active = active;
        let before = std::mem::replace(&mut it.listening, listening.clone());
        if matches!(
            it.status,
            FormStatus::Valid | FormStatus::Invalid | FormStatus::Error
        ) {
            for field in listening.into_iter().filter(|it| !before.contains(it)) {
                self.run_verdict_signal(field);
            }
        }
        has_changed
    }

    /// When the validation in progress ends. `None` while a field is still
    /// being checked, when there is no validation, and when the scene is gone
    /// by then.
    pub(super) fn verdict_at(&self, form: usize) -> Option<Duration> {
        let it = &self.forms[form];
        if it.status != FormStatus::Validating {
            return None;
        }
        let mut settled_at = Duration::ZERO;
        for field in it.active.iter().map(|it| &self.fields[*it]) {
            if field.status() == FieldStatus::Validating {
                return None;
            }
            settled_at = settled_at.max(field.settled_at);
        }
        let at = match it.mode {
            ValidationMode::OnDemand => it.asked_at.max(settled_at).saturating_add(VALIDATION_TIME),
            ValidationMode::Immediate => {
                it.asked_at.saturating_add(VALIDATION_TIME).max(settled_at)
            }
        };
        let is_in_time = match self.life {
            Life::Leaving {
                until: Some(until), ..
            } => at < until,
            _ => true,
        };
        is_in_time.then_some(at)
    }

    /// Lets the second of every validation in progress begin anew. On the web
    /// whatever happens in a scene does that: something is reported, an outcome
    /// runs, or the state changes. A verdict that is due already stays due.
    ///
    /// The clock of a page leaves an immediate form alone, which would otherwise
    /// never be judged beside a story that turns faster than once a second.
    pub(super) fn restart_validations(&mut self) {
        // A late tick may come long after a field was judged.
        let settled_at = self.fields.iter().map(|it| it.settled_at);
        let just_settled = settled_at.filter(|at| *at > self.event_began_at).max();
        let now = just_settled.unwrap_or(self.clock);
        for form in 0..self.forms.len() {
            if self.is_page_clock && self.forms[form].mode == ValidationMode::Immediate {
                continue;
            }
            if self.verdict_at(form).is_none_or(|at| at > now) {
                self.forms[form].asked_at = now;
            }
        }
    }

    /// When an immediate form repeats the checks that failed.
    pub(super) fn next_retry(&self, form: usize) -> Option<Duration> {
        let it = &self.forms[form];
        let repeats = it.mode == ValidationMode::Immediate && it.status == FormStatus::Error;
        let retries = it
            .active
            .iter()
            .filter_map(|it| self.fields[*it].next_retry());
        retries.min().filter(|_| repeats)
    }

    /// Goes on with `tap` once the form is valid. A form that is known to be
    /// wrong drops it.
    pub(super) fn validate_for(&mut self, form: usize, tap: PendingTap) {
        match self.forms[form].status {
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
        let active = &self.forms[form].active;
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
        for field in self.forms[form].listening.clone() {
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
        self.latest_form = Some(form);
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

    /// Reports the forms inside `parent` that came to be displayed. A form that
    /// is inside another one goes first.
    pub(super) fn refresh_displayed_forms(&mut self, parent: Option<usize>) -> bool {
        let mut has_changed = false;
        for form in 0..self.forms.len() {
            if self.forms[form].parent != parent {
                continue;
            }
            has_changed |= self.refresh_displayed_forms(Some(form));
            let it = &self.forms[form];
            let is_displayed = !it.is_child && self.is_built(it.node) && self.has_fields(form);
            if is_displayed && !it.is_displayed {
                self.latest_form = Some(form);
                let origin = self.origin(it.node);
                self.report(Report::FormDisplayed(self.forms[form].info()), &origin);
                has_changed = true;
            }
            self.forms[form].is_displayed = is_displayed;
        }
        has_changed
    }

    /// Whether a field of the form, or of a child form in it, has joined.
    fn has_fields(&self, form: usize) -> bool {
        let mut fields = self.fields.iter().filter(|it| it.scope.form == Some(form));
        fields.any(|it| match it.input {
            Input::ChildForm(child) => self.has_fields(child),
            _ => it.has_joined,
        })
    }

    pub(super) fn form_context(&self, form: usize) -> FormContext {
        FormContext {
            form: self.forms[form].info(),
            is_submitted: self.is_submitted(form),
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
        let mut data = json!({ "type": form.kind.as_str() });
        data["children"] = children.into_iter().collect();
        if let Some(score_id) = form.kind.score_id() {
            data["score_id"] = score_id.into();
        }
        let mut payload = json!({ "status": { "type": self.forms[index].status.as_str() } });
        payload["data"] = data;
        payload
    }
}
