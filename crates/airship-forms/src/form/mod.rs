//! The subscription form: what the user filled in, and registering it.

mod field;
mod view;

use std::{rc::Rc, sync::Arc};

use airship_core::Error;
use airship_ui::{RemoteImage, SelectEvent, TextInputEvent};
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, SharedString,
    Subscription, Window,
};

use self::field::{Field, FieldKind};
use crate::{
    CustomView, Environment, FormChannels, FormSize, FormString, Html, Part, SubscriptionOptions,
    SubscriptionServices, i18n::Strings, markup::Base, theme::Skin,
};

pub use self::field::FormField;

/// An address that Airship now sends messages to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Registration {
    Email {
        address: String,
        channel_id: String,
    },
    Sms {
        /// Digits only, with the country code.
        msisdn: String,
        sender: String,
        channel_id: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum SubscriptionEvent {
    /// The user changed something in the form.
    Edited,
    /// Emitted once for each address of a form that asks for both kinds.
    Registered(Registration),
    /// The form shows a message and keeps what the user typed.
    Failed(Error),
    /// The user wants the form gone. Only a [`CustomView`] emits it, which closes the modal
    /// around the form.
    Dismissed,
}

enum Phase {
    Editing,
    Submitting,
    Done,
}

/// Asks for an email address, a phone number or both, and registers them.
///
/// Render it anywhere, or in a [`SubscriptionModal`](crate::SubscriptionModal). What the user
/// submitted is registered even if the form is dropped meanwhile. Only the
/// [`SubscriptionServices`] hear the outcome then.
pub struct SubscriptionForm {
    services: Arc<dyn SubscriptionServices>,
    environment: Environment,
    size: FormSize,
    skin: Skin,
    view: Option<CustomView<Self>>,
    strings: Strings<FormString>,
    terms: SharedString,
    banner: Option<Entity<RemoteImage>>,
    fields: Vec<Field>,
    accepts_terms: bool,
    /// Mistakes are pointed out only after the first attempt to submit.
    was_submitted: bool,
    /// What went wrong with the form as a whole.
    problem: Option<FormString>,
    phase: Phase,
    focus: FocusHandle,
    terms_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SubscriptionEvent> for SubscriptionForm {}

impl Focusable for SubscriptionForm {
    /// The first field.
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.fields.first() {
            Some(field) => field.input.focus_handle(cx),
            None => self.focus.clone(),
        }
    }
}

impl SubscriptionForm {
    pub fn new(
        options: SubscriptionOptions,
        services: Arc<dyn SubscriptionServices>,
        environment: Environment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (language, text) = options.text.pick(&environment.locale);
        let strings = Strings::new(language, text.own.clone());
        let terms = text.terms.clone();
        let mut fields = Vec::new();
        let (email, sms) = match options.channels {
            FormChannels::Email(email) => (Some(email), None),
            FormChannels::Sms(sms) => (None, Some(sms)),
            FormChannels::Both(email, sms) => (Some(email), Some(sms)),
        };
        fields.extend(email.map(|email| Field::email(email, window, cx)));
        fields.extend(sms.map(|sms| Field::phone(sms, &strings, window, cx)));

        let banner = Some(strings.get(FormString::BannerUrl))
            .filter(|url| !url.is_empty())
            .map(|url| cx.new(|cx| RemoteImage::new(url, environment.images.clone(), cx)));

        let mut subscriptions = vec![cx.observe_window_appearance(window, |form, window, cx| {
            form.skin = Skin::new(form.skin.theme.clone(), window);
            form.paint(cx);
            cx.notify();
        })];
        for (ix, field) in fields.iter_mut().enumerate() {
            field.set_error(None, &strings, cx);
            subscriptions.push(cx.subscribe_in(
                &field.input,
                window,
                move |form, _, event, window, cx| match event {
                    TextInputEvent::Changed => form.edited(Some(ix), cx),
                    TextInputEvent::Submitted => form.submit(window, cx),
                },
            ));
            if let FieldKind::Phone {
                country: Some(country),
                ..
            } = &field.kind
            {
                subscriptions.push(
                    cx.subscribe(country, move |form, _, SelectEvent::Changed, cx| {
                        form.edited(Some(ix), cx)
                    }),
                );
            }
        }

        let form = Self {
            services,
            environment,
            size: options.size,
            skin: Skin::new(Rc::new(options.theme), window),
            view: options.view,
            strings,
            terms,
            banner,
            fields,
            accepts_terms: false,
            was_submitted: false,
            problem: None,
            phase: Phase::Editing,
            focus: cx.focus_handle(),
            terms_focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        form.paint(cx);
        form
    }

    /// Whether everything is registered and the form shows its success message.
    pub fn is_complete(&self) -> bool {
        matches!(self.phase, Phase::Done)
    }

    pub fn is_submitting(&self) -> bool {
        matches!(self.phase, Phase::Submitting)
    }

    /// Whether the user tried to submit what the form holds now.
    pub(crate) fn was_submitted(&self) -> bool {
        self.was_submitted
    }

    /// A text of the form in the language of the user.
    pub fn text(&self, string: FormString) -> Html {
        let text = self.html(format!("{string:?}"), self.strings.get(string));
        match string {
            FormString::Submit | FormString::Submitting => text.without_links(),
            _ => text,
        }
    }

    fn html(&self, id: impl Into<SharedString>, markup: SharedString) -> Html {
        let base = Base::form(self.skin.palette().accent);
        Html::new(id, markup, base, &self.environment.open_url)
    }

    /// The fields that the user has to see, in their order.
    pub fn fields(&self) -> impl Iterator<Item = FormField<'_>> {
        self.fields.iter().map(|field| FormField::new(self, field))
    }

    /// The text that the user has to accept.
    pub fn terms(&self) -> Html {
        self.html("terms", self.terms.clone())
    }

    pub fn accepts_terms(&self) -> bool {
        self.accepts_terms
    }

    /// Does nothing while a registration is under way and after it succeeded.
    pub fn set_accepts_terms(&mut self, accepts: bool, cx: &mut Context<Self>) {
        if matches!(self.phase, Phase::Editing) {
            self.accepts_terms = accepts;
            self.edited(None, cx);
        }
    }

    /// Where the focus goes if the user submits without accepting the terms.
    pub fn terms_focus(&self) -> &FocusHandle {
        &self.terms_focus
    }

    /// Tells a user who submitted without accepting the terms to accept them.
    pub fn terms_error(&self) -> Option<Html> {
        let is_missing = self.was_submitted && !self.accepts_terms;
        is_missing.then(|| self.text(FormString::TermsRequired))
    }

    /// What went wrong with the form as a whole.
    pub fn problem(&self) -> Option<Html> {
        self.problem.map(|problem| self.text(problem))
    }

    /// What a complete form says below its heading, if the app gave a text for that.
    pub fn success_message(&self) -> Option<Html> {
        let confirms = self.fields.iter().any(|field| {
            let FieldKind::Email(channel) = &field.kind else {
                return false;
            };
            field.registered && channel.is_double_opt_in()
        });
        let given = |string| Some(self.text(string)).filter(|text| !text.is_empty());
        given(FormString::ConfirmMessage)
            .filter(|_| confirms)
            .or_else(|| given(FormString::SuccessMessage))
    }

    /// The picture that the texts name, if they name one.
    pub fn banner(&self) -> Option<Entity<RemoteImage>> {
        self.banner.clone()
    }

    /// Empties the form for another address. Does nothing while one is being registered.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        if self.is_submitting() {
            return;
        }
        for field in &mut self.fields {
            field.clear(&self.strings, cx);
        }
        self.accepts_terms = false;
        self.was_submitted = false;
        self.problem = None;
        self.phase = Phase::Editing;
        self.paint(cx);
        cx.notify();
    }

    /// Registers what the user typed, or points out what is wrong with it. Does nothing while
    /// a registration is under way and after it succeeded.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Editing) {
            return;
        }
        self.was_submitted = true;
        self.problem = None;
        let Some(addresses) = self.check(cx) else {
            self.paint(cx);
            self.focus_mistake(window, cx);
            cx.notify();
            return;
        };
        if addresses.is_empty() {
            // One address was registered before, and the user gave up on the other.
            self.phase = Phase::Done;
            cx.notify();
            return;
        }
        for field in &self.fields {
            field.set_disabled(true, cx);
        }
        let had_focus = self.focus.contains_focused(window, cx);
        let now_ms = self.environment.clock.now_ms();
        let registrations: Vec<_> = addresses
            .into_iter()
            .map(|(ix, address)| (ix, self.register(ix, address, now_ms)))
            .collect();
        cx.spawn_in(window, async move |form, cx| {
            let mut left = registrations.len();
            for (ix, registering) in registrations {
                let result = registering.await;
                left -= 1;
                // Fails once the form is gone, which is no reason to skip the other address.
                form.update_in(cx, |form, window, cx| {
                    form.settle(ix, result, cx);
                    if left == 0 {
                        form.finish(had_focus, window, cx);
                    }
                })
                .ok();
            }
        })
        .detach();
        self.phase = Phase::Submitting;
        self.paint(cx);
        cx.notify();
    }

    /// The addresses to register, unless something has to be corrected first.
    fn check(&mut self, cx: &mut Context<Self>) -> Option<Vec<(usize, String)>> {
        let is_only_field = self.fields.len() == 1;
        let mut addresses = Vec::new();
        let mut correct = self.accepts_terms;
        for (ix, field) in self.fields.iter_mut().enumerate() {
            if field.registered || (field.is_empty(cx) && !is_only_field) {
                field.set_error(None, &self.strings, cx);
                continue;
            }
            let address = field.address(cx);
            field.set_error(address.as_ref().err().copied(), &self.strings, cx);
            match address {
                Ok(address) => addresses.push((ix, address)),
                Err(_) => correct = false,
            }
        }
        let nothing_given = self
            .fields
            .iter()
            .all(|field| !field.registered && field.is_empty(cx));
        if nothing_given && !is_only_field {
            self.problem = Some(FormString::MissingAddress);
            correct = false;
        }
        correct.then_some(addresses)
    }

    fn focus_mistake(&self, window: &mut Window, cx: &mut Context<Self>) {
        let wrong = self.fields.iter().find(|field| field.error.is_some());
        let missing = self
            .fields
            .first()
            .filter(|_| self.problem == Some(FormString::MissingAddress));
        match wrong.or(missing) {
            Some(field) => field.focus(window, cx),
            // A view of the app's own may have no control with this focus.
            None if self.terms_focus.is_rendered(window) => window.focus(&self.terms_focus, cx),
            None => {}
        }
    }

    fn register(
        &self,
        ix: usize,
        address: String,
        now_ms: i64,
    ) -> impl Future<Output = Result<Registration, Error>> + use<> {
        enum Channel {
            Email(crate::EmailChannel),
            Sms(String),
        }
        let channel = match &self.fields[ix].kind {
            FieldKind::Email(channel) => Channel::Email(channel.clone()),
            FieldKind::Phone { channel, .. } => Channel::Sms(channel.sender.clone()),
        };
        let services = self.services.clone();
        async move {
            match channel {
                Channel::Email(channel) => {
                    let options = channel.options(now_ms).await?;
                    let channel_id = services.register_email(&address, options).await?;
                    Ok(Registration::Email {
                        address,
                        channel_id,
                    })
                }
                Channel::Sms(sender) => {
                    let channel_id = services.register_sms(&address, &sender).await?;
                    Ok(Registration::Sms {
                        msisdn: address,
                        sender,
                        channel_id,
                    })
                }
            }
        }
    }

    fn settle(&mut self, ix: usize, result: Result<Registration, Error>, cx: &mut Context<Self>) {
        match result {
            Ok(registration) => {
                self.fields[ix].registered = true;
                cx.emit(SubscriptionEvent::Registered(registration));
            }
            Err(error) => {
                if is_refusal(&error) {
                    let refused = Some(FormString::Refused);
                    self.fields[ix].set_error(refused, &self.strings, cx);
                } else if error.is_retryable() {
                    self.problem = Some(FormString::Unreachable);
                } else {
                    self.problem = Some(FormString::Failed);
                }
                cx.emit(SubscriptionEvent::Failed(error));
            }
        }
    }

    fn finish(&mut self, had_focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let is_with_user = had_focus && !self.has_moved_on(window, cx);
        let failed = self.problem.is_some() || self.fields.iter().any(|f| f.error.is_some());
        if !failed {
            self.phase = Phase::Done;
            if is_with_user {
                // The focused control is about to go, and the keyboard would go nowhere.
                window.focus(&self.focus, cx);
            }
            return;
        }
        self.phase = Phase::Editing;
        for field in self.fields.iter().filter(|field| !field.registered) {
            field.set_disabled(false, cx);
        }
        self.paint(cx);
        let unfinished = self.fields.iter().find(|field| !field.registered);
        if let Some(field) = unfinished.filter(|_| is_with_user) {
            field.focus(window, cx);
        }
    }

    /// Whether the user has moved on to something outside the form.
    fn has_moved_on(&self, window: &Window, cx: &App) -> bool {
        window.focused(cx).is_some_and(|focused| {
            focused.is_rendered(window)
                && !focused.contains(&self.focus, window)
                && !self.focus.contains(&focused, window)
        })
    }

    fn edited(&mut self, ix: Option<usize>, cx: &mut Context<Self>) {
        self.problem = None;
        if let Some(ix) = ix.filter(|_| self.was_submitted) {
            let is_optional = self.fields.len() > 1;
            let field = &mut self.fields[ix];
            let error = field.address(cx).err();
            let error = error.filter(|_| !(is_optional && field.is_empty(cx)));
            field.set_error(error, &self.strings, cx);
            self.paint(cx);
        }
        cx.emit(SubscriptionEvent::Edited);
        cx.notify();
    }

    fn paint(&self, cx: &mut Context<Self>) {
        for field in &self.fields {
            field.paint(&self.skin, &self.strings, cx);
        }
        if let Some(banner) = &self.banner {
            banner.update(cx, |banner, cx| {
                banner.set_style(|style| self.skin.dress(Part::Banner, style), cx);
            });
        }
    }
}

/// Whether the server understood the request and did not like the address in it.
fn is_refusal(error: &Error) -> bool {
    matches!(error, Error::Validation(_) | Error::InvalidValue(_))
        || matches!(error.status(), Some(400 | 422))
}
