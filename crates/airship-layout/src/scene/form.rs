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
use crate::name;
use crate::report::{
    AnswerDetail, Cause, FormAnswer, FormContext, FormInfo, FormResult, Registered, Report,
};

/// The controllers with one identifier are one form, wherever they are. All but
/// the way of validating is that of the first of them.
#[derive(Debug, Clone)]
pub(super) struct Form {
    /// The first controller.
    pub node: NodeId,
    /// The form around the first controller, which precedes this one.
    pub parent: Option<usize>,
    /// Empty for a form without one.
    identifier: String,
    kind: FormKind,
    response_type: Option<String>,
    /// That of the controller around the input or button that was used last.
    pub mode: ValidationMode,
    overrides: RegistrationOverrides,
    pub status: FormStatus,
    /// The controller around the button that handed it in, as position in
    /// `SceneState::form_views`. Whether the form reports, or leaves its answers
    /// to the form around it, goes by that.
    sent_from: Option<usize>,
    /// The fields that count at the moment. See `is_active`.
    pub active: Vec<usize>,
    /// Their inputs that are not switched off. Only these run the signals of a
    /// validation.
    listening: Vec<Listener>,
    /// When the second of the validation in progress began, see `restart_validations`.
    asked_at: Duration,
    /// The taps that go on once the form is valid.
    waiting: Vec<PendingTap>,
}

/// One controller of a form.
#[derive(Debug, Clone)]
pub(super) struct FormView {
    node: NodeId,
    form: usize,
    /// The controller around it, as position in `SceneState::form_views`.
    outer: Option<usize>,
    is_child: bool,
    mode: ValidationMode,
    info: FormInfo,
    is_built: bool,
    /// Whether it is switched on and has an input. Airship hears of it each time
    /// that this comes true.
    is_displayed: bool,
}

/// An input that hears the verdict of its form, and hears it again when one of its `pages` changes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Listener {
    field: usize,
    /// Position in `Field::views`.
    view: usize,
    /// Where the pagers around it are, from the inside.
    pages: Vec<Option<usize>>,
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
            mode: controller.validation_mode,
            overrides: controller.registration_overrides.clone(),
            status: FormStatus::PendingValidation,
            sent_from: None,
            active: Vec::new(),
            listening: Vec::new(),
            asked_at: Duration::ZERO,
            waiting: Vec::new(),
        }
    }

    pub fn info(&self) -> FormInfo {
        info(&self.identifier, self.response_type.as_ref())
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

/// How events name a form. The Web SDK goes by the response type alone, whatever
/// the type of the view is.
fn info(identifier: &str, response_type: Option<&String>) -> FormInfo {
    FormInfo {
        identifier: identifier.to_owned(),
        form_type: match response_type.map(String::as_str) {
            Some("nps") => "nps",
            _ => "form",
        },
        response_type: response_type.cloned(),
    }
}

impl SceneState {
    /// Adds the controller `node`, and its form unless that is known already.
    pub(super) fn add_form(
        &mut self,
        node: NodeId,
        controller: &FormController,
        parent: Option<NodeId>,
        outer: Scope,
    ) -> usize {
        let name = &controller.identifier;
        let known = self.forms.iter().position(|it| it.identifier == *name);
        let form = known.unwrap_or_else(|| {
            self.forms.push(Form::new(node, controller, outer.form));
            self.forms.len() - 1
        });
        self.form_views.push(FormView {
            node,
            form,
            outer: parent.and_then(|it| self.form_view_around(it)),
            is_child: controller.is_child() && outer.form.is_some(),
            mode: controller.validation_mode,
            info: info(name, controller.response_type.as_ref()),
            is_built: false,
            is_displayed: false,
        });
        // A form is no answer of its own, nor of one that is an answer of it.
        if let Some(outer_form) = outer.form
            && controller.is_child()
            && !self.holds(form, outer_form)
        {
            let field = Field::for_child_form(name, node, form, outer);
            self.add_field(field, parent);
        }
        form
    }

    fn holds(&self, form: usize, other: usize) -> bool {
        let is_in = |field: &Field| match field.input {
            Input::ChildForm(child) => field.form == Some(form) && self.holds(child, other),
            _ => false,
        };
        form == other || self.fields.iter().any(is_in)
    }

    /// The innermost form controller that `node` is or is in.
    pub(super) fn form_view_around(&self, node: NodeId) -> Option<usize> {
        let mut around = self.up_from(node);
        around.find_map(|node| self.form_views.iter().position(|it| it.node == node))
    }

    /// Validates the form around `node` the way its controller there asks for.
    pub(super) fn take_mode(&mut self, node: NodeId) {
        if let Some(view) = self.form_view_around(node) {
            let FormView { form, mode, .. } = self.form_views[view];
            self.forms[form].mode = mode;
        }
    }

    /// Whether a field counts. Fields that were never switched on and fields on
    /// pages that the user has not reached do not, and neither do child forms
    /// before they are submitted.
    fn is_active(&self, index: usize) -> bool {
        let field = &self.fields[index];
        let sent_from = match field.input {
            Input::ChildForm(form) => self.sent_from(form).map(|it| it.node),
            _ => None,
        };
        let mut views = field.views.iter();
        views.any(|it| (it.has_joined || sent_from == Some(it.node)) && self.has_reached(it.scope))
    }

    /// Whether every pager around has come to the page that `scope` is on. The
    /// first page of a pager is of no use to a user who has yet to come to the
    /// page that holds the pager.
    fn has_reached(&self, scope: Scope) -> bool {
        scope.pager.is_none_or(|it| {
            let has_come = |page| self.has_reached_page(it, page);
            scope.page.is_none_or(has_come) && self.has_reached(self.pagers[it].outer)
        })
    }

    /// Lets every form find its fields anew, as long as the scene was never on
    /// screen. What is switched on only until the host has described itself was
    /// seen by nobody.
    pub(super) fn forget_unseen_fields(&mut self) {
        if self.first_displayed_at.is_some() {
            return;
        }
        for view in self.fields.iter_mut().flat_map(|it| &mut it.views) {
            view.has_joined = false;
        }
        for form in &mut self.forms {
            form.active.clear();
        }
        for view in &mut self.form_views {
            view.is_built = false;
        }
        self.built_forms.clear();
    }

    /// Whether the form itself was handed in. The forms around it and inside it
    /// go their own way, so each of them can still be answered and sent.
    pub(super) fn is_submitted(&self, form: usize) -> bool {
        self.forms[form].status == FormStatus::Submitted
    }

    fn sent_from(&self, form: usize) -> Option<&FormView> {
        self.forms[form].sent_from.map(|it| &self.form_views[it])
    }

    /// Whether every behaviour lets the view `node` be used.
    pub(super) fn allows(&self, behaviors: &[EnableBehavior], node: NodeId) -> bool {
        let scope = self.origin(node).scope;
        behaviors.iter().all(|behavior| match behavior {
            EnableBehavior::FormValidation => {
                let form_view = self.form_view_around(node);
                form_view.is_none_or(|it| self.allows_validated_views(it))
            }
            EnableBehavior::FormSubmission => scope.form.is_none_or(|it| !self.is_submitted(it)),
            EnableBehavior::PagerNext => scope
                .pager
                .is_some_and(|it| self.state_of_pager(it).has_next()),
            EnableBehavior::PagerPrevious => scope
                .pager
                .is_some_and(|it| self.state_of_pager(it).has_previous()),
        })
    }

    /// Whether a form controller lets the `form_validation` views in it be used.
    /// An immediate one goes by the answers that the form cannot do without, as
    /// they are now.
    fn allows_validated_views(&self, form_view: usize) -> bool {
        let FormView { form, mode, .. } = self.form_views[form_view];
        let it = &self.forms[form];
        let mut fields = it.active.iter().map(|it| &self.fields[*it]);
        !self.is_submitted(form)
            && match mode {
                ValidationMode::OnDemand => {
                    !matches!(it.status, FormStatus::Invalid | FormStatus::Validating)
                }
                ValidationMode::Immediate => {
                    !fields.any(|it| it.rule.validation.required && it.is_wrong())
                }
            }
    }

    /// Brings every form up to date with its fields and with the clock.
    pub(super) fn refresh_forms(&mut self) -> bool {
        for field in 0..self.fields.len() {
            if matches!(self.fields[field].input, Input::ChildForm(_)) {
                continue;
            }
            for view in 0..self.fields[field].views.len() {
                let is_built = self.is_built(self.fields[field].views[view].node);
                self.fields[field].views[view].has_joined |= is_built;
            }
        }
        let mut has_changed = self.refresh_built_forms();
        for form in self.forms_from_the_inside() {
            // What a child form handed in is part of its parent's answers, so
            // it stays when the user turns the page.
            if self.sent_from(form).is_none_or(|it| !it.is_child) {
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

    /// Puts the form of every controller that was switched on last in
    /// `built_forms`.
    fn refresh_built_forms(&mut self) -> bool {
        let first = self.built_forms.first().copied();
        for index in self.form_views_from_the_inside() {
            let FormView { node, form, .. } = self.form_views[index];
            let is_built = self.is_built(node);
            let was_built = std::mem::replace(&mut self.form_views[index].is_built, is_built);
            if is_built && !was_built {
                self.built_forms.retain(|it| *it != form);
                self.built_forms.push(form);
            }
        }
        self.built_forms.first().copied() != first
    }

    /// The form controllers in the order of the layout, but each after those
    /// inside it.
    fn form_views_from_the_inside(&self) -> Vec<usize> {
        fn add(views: &[FormView], outer: Option<usize>, order: &mut Vec<usize>) {
            for (index, _) in views.iter().enumerate().filter(|it| it.1.outer == outer) {
                add(views, Some(index), order);
                order.push(index);
            }
        }
        let mut order = Vec::with_capacity(self.form_views.len());
        add(&self.form_views, None, &mut order);
        order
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
    /// validation, or comes back to it, learns the verdict at once. So does one in a pager that was
    /// turned.
    fn refresh_active(&mut self, form: usize) -> bool {
        let active: Vec<_> = (0..self.fields.len())
            .filter(|it| self.fields[*it].form == Some(form) && self.is_active(*it))
            .collect();
        let listening = self.listeners(&active);
        let is_turning = self.is_turning();
        let it = &mut self.forms[form];
        let has_changed = it.active != active;
        it.active = active;
        if is_turning {
            // Only the page where the turn ends counts.
            return has_changed;
        }
        let before = std::mem::replace(&mut it.listening, listening.clone());
        if matches!(
            it.status,
            FormStatus::Valid | FormStatus::Invalid | FormStatus::Error
        ) {
            for listener in listening.into_iter().filter(|it| !before.contains(it)) {
                self.run_verdict_signal(&listener);
            }
        }
        has_changed
    }

    /// The inputs of `fields` that are switched on, in the order of the layout.
    fn listeners(&self, fields: &[usize]) -> Vec<Listener> {
        let mut listeners = Vec::new();
        for field in fields {
            // A child form has no signals.
            if matches!(self.fields[*field].input, Input::ChildForm(_)) {
                continue;
            }
            for (view, it) in self.fields[*field].views.iter().enumerate() {
                if self.is_built(it.node) {
                    listeners.push(Listener {
                        field: *field,
                        view,
                        pages: self.pages_around(it.scope.pager),
                    });
                }
            }
        }
        listeners.sort_by_key(|it| self.fields[it.field].views[it.view].order);
        listeners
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
            Life::Leaving { until, .. } => at < until,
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
        self.take_mode(tap.node);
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
        for listener in self.forms[form].listening.clone() {
            self.run_verdict_signal(&listener);
        }
        let waiting = std::mem::take(&mut self.forms[form].waiting);
        if status == FormStatus::Valid && !waiting.is_empty() {
            // A tap that waited for the check of its form is still a tap.
            self.cause = Cause::User;
            self.finish_taps(form, waiting);
        }
    }

    /// Runs `on_valid` or `on_error` of an input whose form was validated. A
    /// toggle has neither on the web, nor has a text input without a name.
    ///
    /// A signal that turns the page brings the next verdict. In a pager that wraps, this never ends
    /// on the web. Here a signal that follows from another one stops where it has been before.
    fn run_verdict_signal(&mut self, listener: &Listener) {
        let field = &self.fields[listener.field];
        let view = &field.views[listener.view];
        let Some(form) = field.form else { return };
        let is_nameless_text = !view.is_named && field.input.text().is_some();
        if is_nameless_text || matches!(field.input, Input::Toggle { .. }) {
            return;
        }
        let rule = &view.rule.validation;
        let was_asked_for = || rule.required && self.forms[form].mode == ValidationMode::OnDemand;
        let outcomes = match field.status() {
            FieldStatus::Valid => &rule.on_valid,
            FieldStatus::Invalid | FieldStatus::Error => &rule.on_error,
            FieldStatus::Pending if was_asked_for() => &rule.on_error,
            FieldStatus::Pending | FieldStatus::Validating => return,
        };
        let (outcomes, node) = (outcomes.clone(), view.node);
        let is_new = (self.verdicts_seen).insert(self.situation((listener.field, listener.view)));
        if is_new || !self.follows_verdict {
            let origin = Origin {
                is_verdict: true,
                ..self.origin(node)
            };
            self.enqueue(&outcomes, &origin);
        }
    }

    /// Hands in the answers of a form that is valid.
    pub(super) fn submit_form(&mut self, form: usize, button: NodeId, origin: &Origin) {
        let result = self.report_of(form);
        self.forms[form].status = FormStatus::Submitted;
        self.forms[form].sent_from = self.form_view_around(button);
        if self.sent_from(form).is_some_and(|it| it.is_child) {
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
        // A child form answers in the name of the controller it was sent from.
        let info = self.sent_from(form).map(|it| it.info.clone());
        FormResult {
            form: FormInfo {
                form_type: it.kind.as_str(),
                ..info.unwrap_or_else(|| it.info())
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
            Input::Sms { .. } => {
                let sender = field.locale.as_ref()?.registration.clone();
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
            let name = &field.rule.attribute_name;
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

    /// Reports the forms that came to be displayed, each controller for itself.
    pub(super) fn refresh_displayed_forms(&mut self) -> bool {
        let mut has_changed = false;
        for index in self.form_views_from_the_inside() {
            let it = &self.form_views[index];
            let is_displayed = !it.is_child && self.is_built(it.node) && self.has_inputs(index);
            if is_displayed && !it.is_displayed {
                self.latest_form = Some(it.form);
                let report = Report::FormDisplayed(it.info.clone());
                self.report(report, &self.origin(it.node));
                has_changed = true;
            }
            self.form_views[index].is_displayed = is_displayed;
        }
        has_changed
    }

    /// Whether an input in the form controller, or in a child form in it, has
    /// joined.
    fn has_inputs(&self, form_view: usize) -> bool {
        let is_around = |view: Option<usize>| {
            let mut around = std::iter::successors(view, |it| {
                let it = &self.form_views[*it];
                it.outer.filter(|_| it.is_child)
            });
            around.any(|it| it == form_view)
        };
        let mut views = self.fields.iter().flat_map(|it| &it.views);
        views.any(|it| it.has_joined && is_around(it.form_view))
    }

    /// Nothing tells of a form without an identifier or with an empty one, nor that one was handed in
    /// to the form around it.
    pub(super) fn form_context(&self, form: usize) -> Option<FormContext> {
        let is_submitted = self.sent_from(form).is_some_and(|it| !it.is_child);
        let form = self.forms[form].info();
        name::is_told_in_contexts(&form.identifier).then_some(FormContext { form, is_submitted })
    }

    /// `$forms.current` in `form`. Views outside all forms, or in one that is not
    /// told of, hear of the form that was built first, which can be one that has nothing to say.
    pub(super) fn form_payload(&self, form: Option<usize>) -> Value {
        let is_told = |it: &usize| name::is_told_in_contexts(&self.forms[*it].identifier);
        let first = || self.built_forms.first().copied();
        let index = form.filter(is_told).or_else(first).filter(is_told);
        let Some(form) = index.map(|it| &self.forms[it]) else {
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
        let children: Value = children.into_iter().collect();
        json!({
            "data": { "children": children },
            "status": { "type": form.status.as_str() },
        })
    }
}
