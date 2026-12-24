//! The fields that ask for a new email address or phone number.

use airship_remote::preference_center::{
    ErrorMessages, ManagementAction, Registration, SmsOptions, SmsSender,
};
use airship_ui::{
    InputColors, Select, SelectColors, SelectEvent, SelectOption, TextInput, TextInputEvent,
};
use gpui::{
    App, AppContext, Context, Entity, EntityId, Focusable, SharedString, StyleRefinement, Styled,
    Subscription, Window, px,
};

use super::PreferenceCenterView;
use crate::{
    rows::AddControl, services::NewContactChannel, text::PreferenceCenterText,
    theme::PreferenceCenterColors,
};

pub(super) struct AddressForm {
    pub(super) action: ManagementAction,
    registration: Registration,
    pub(super) input: Entity<TextInput>,
    /// Only if there is something to choose.
    pub(super) country: Option<Entity<Select>>,
    pub(super) error: Option<SharedString>,
    pub(super) sending: bool,
    _subscriptions: Vec<Subscription>,
}

impl AddressForm {
    pub(super) fn new(
        control: AddControl,
        text: &PreferenceCenterText,
        window: &mut Window,
        cx: &mut Context<PreferenceCenterView>,
    ) -> Self {
        let input = cx.new(|cx| TextInput::single_line(window, cx));
        let on_input = cx.subscribe_in(
            &input,
            window,
            |view, _, event: &TextInputEvent, window, cx| match event {
                TextInputEvent::Changed => view.address_changed(cx),
                TextInputEvent::Submitted => view.submit_address(window, cx),
            },
        );
        let mut subscriptions = vec![on_input];
        let country = match &control.registration {
            Registration::Sms(options) if options.senders.len() > 1 => {
                let label = or(&options.country_label, &text.country);
                let country = countries(options, label, window, cx);
                subscriptions.push(cx.subscribe(&country, |view, _, _: &SelectEvent, cx| {
                    view.address_changed(cx)
                }));
                Some(country)
            }
            _ => None,
        };
        let mut form = Self {
            action: control.action,
            registration: control.registration,
            input,
            country,
            error: None,
            sending: false,
            _subscriptions: subscriptions,
        };
        form.set_error(None, text, cx);
        form
    }

    pub(super) fn country_name(&self, text: &PreferenceCenterText) -> Option<SharedString> {
        match &self.registration {
            Registration::Sms(options) if self.country.is_some() => {
                Some(or(&options.country_label, &text.country))
            }
            _ => None,
        }
    }

    pub(super) fn id(&self) -> EntityId {
        self.input.entity_id()
    }

    /// The first field, which has focus when the dialog opens.
    pub(super) fn focus_handle(&self, cx: &App) -> gpui::FocusHandle {
        self.input.focus_handle(cx)
    }

    /// What the field for the address is called.
    pub(super) fn name(&self, text: &PreferenceCenterText) -> SharedString {
        let (label, fallback) = match &self.registration {
            Registration::Email(options) => (&options.address_label, &text.email),
            Registration::Sms(options) => (&options.msisdn_label, &text.phone),
        };
        or(label, fallback)
    }

    /// What the user typed, or `None` if it cannot be an address.
    pub(super) fn address(&self, cx: &App) -> Option<NewContactChannel> {
        let typed = self.input.read(cx).text().trim();
        match &self.registration {
            Registration::Email(options) => is_email(typed).then(|| NewContactChannel::Email {
                address: typed.to_owned(),
                properties: options.properties.clone().unwrap_or_default(),
            }),
            Registration::Sms(options) => {
                let number: String = typed.chars().filter(char::is_ascii_digit).collect();
                let sender = self.sender(options, cx)?.clone();
                (!number.is_empty()).then_some(NewContactChannel::Sms { number, sender })
            }
        }
    }

    fn sender<'a>(&self, options: &'a SmsOptions, cx: &App) -> Option<&'a SmsSender> {
        let country = self.country.as_ref().and_then(|country| {
            let chosen = country.read(cx).selected()?;
            chosen.value.parse::<usize>().ok()
        });
        options.senders.get(country.unwrap_or(0))
    }

    pub(super) fn reject(&mut self, text: &PreferenceCenterText, cx: &mut App) {
        let error = or(&self.error_messages().invalid, &text.invalid_address);
        self.set_error(Some(error), text, cx);
    }

    pub(super) fn tell_failed(&mut self, text: &PreferenceCenterText, cx: &mut App) {
        let error = or(&self.error_messages().other, &text.action_failed);
        self.set_error(Some(error), text, cx);
    }

    fn error_messages(&self) -> &ErrorMessages {
        match &self.registration {
            Registration::Email(options) => &options.error_messages,
            Registration::Sms(options) => &options.error_messages,
        }
    }

    /// Also puts the error into the name of the field, because GPUI cannot link the two.
    pub(super) fn set_error(
        &mut self,
        error: Option<SharedString>,
        text: &PreferenceCenterText,
        cx: &mut App,
    ) {
        self.error = error;
        let name = self.name(text);
        let label = match &self.error {
            Some(error) => format!("{name}. {error}").into(),
            None => name,
        };
        self.input
            .update(cx, |input, cx| input.set_label(label, cx));
    }

    pub(super) fn paint(&self, colors: &PreferenceCenterColors, cx: &mut App) {
        let placeholder = match &self.registration {
            Registration::Email(options) => options.placeholder_text.clone(),
            Registration::Sms(options) => self
                .sender(options, cx)
                .and_then(|sender| sender.placeholder_text.clone()),
        };
        let border = match self.error {
            Some(_) => colors.error,
            None => colors.control,
        };
        self.input.update(cx, |input, cx| {
            input.set_placeholder(placeholder.unwrap_or_default(), cx);
            input.set_style(|style| boxed(style, colors).border_color(border), cx);
            input.set_focused_style(|style| style.border_color(colors.accent), cx);
            let colors = InputColors {
                placeholder: colors.secondary_text,
                selection: colors.accent.opacity(0.3),
                caret: Some(colors.accent),
            };
            input.set_colors(colors, cx);
        });
        let Some(country) = &self.country else {
            return;
        };
        country.update(cx, |country, cx| {
            country.set_style(|style| boxed(style, colors), cx);
            country.set_focused_style(|style| style.border_color(colors.accent), cx);
            let colors = SelectColors {
                placeholder: colors.secondary_text,
                options: colors.surface,
                options_border: colors.control,
                highlight: colors.accent.opacity(0.2),
            };
            country.set_colors(colors, cx);
        });
    }
}

fn countries(
    options: &SmsOptions,
    label: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Select> {
    // One number can send to several countries, so only the position tells them apart.
    let countries = options.senders.iter().enumerate().map(|(ix, sender)| {
        let label = format!("{} ({})", sender.display_name, sender.country_calling_code);
        SelectOption::new(ix.to_string(), label)
    });
    cx.new(|cx| {
        let mut select = Select::new(countries.collect(), window, cx);
        select.set_label(label, cx);
        select.set_selected(Some("0"), cx);
        select
    })
}

fn boxed(style: StyleRefinement, colors: &PreferenceCenterColors) -> StyleRefinement {
    style
        .w_full()
        .px_3()
        .py(px(7.))
        .border_1()
        .border_color(colors.control)
        .rounded(px(8.))
        .bg(colors.surface)
        .text_color(colors.text)
}

fn or(words: &Option<String>, fallback: &SharedString) -> SharedString {
    match words {
        Some(words) => words.clone().into(),
        None => fallback.clone(),
    }
}

/// Catches slips of the finger. Airship has the last word.
fn is_email(typed: &str) -> bool {
    let is_clean = !typed.contains(|c: char| c.is_whitespace() || c.is_control());
    let Some((local, domain)) = typed.rsplit_once('@') else {
        return false;
    };
    let has_dot = domain
        .rsplit_once('.')
        .is_some_and(|(name, top)| !name.is_empty() && !top.is_empty());
    is_clean && !local.is_empty() && has_dot
}
