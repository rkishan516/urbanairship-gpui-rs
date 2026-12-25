use std::sync::Arc;

use airship_channel::{CommercialConsent, EmailOptions, TrackingConsent};
use airship_core::Result;
use futures::future::BoxFuture;
use serde_json::{Map, Value};

use crate::{
    CustomView, SubscriptionForm, address::Country, i18n::Translations, text::FormText,
    theme::Theme,
};

/// What a subscription form asks for and how it looks.
#[derive(Clone)]
pub struct SubscriptionOptions {
    pub channels: FormChannels,
    pub size: FormSize,
    pub text: Translations<FormText>,
    pub theme: Theme,
    /// Draws the form in place of this crate, also in a modal. The fields still take their look
    /// from the theme.
    ///
    /// ```
    /// use airship_forms::{CustomView, FormString, SubscriptionForm, SubscriptionOptions};
    /// use airship_ui::{Button, Toggle};
    /// use gpui::{ParentElement, Styled, StatefulInteractiveElement, div, green, red};
    ///
    /// fn draw_it_myself(options: &mut SubscriptionOptions) {
    ///     options.view = Some(CustomView::new(|form: &SubscriptionForm, _, cx| {
    ///         let page = div().flex().flex_col().gap_2();
    ///         if form.is_complete() {
    ///             return page.child(form.text(FormString::SuccessHeading));
    ///         }
    ///         let accept = cx.listener(|form: &mut SubscriptionForm, accepts: &bool, _, cx| {
    ///             form.set_accepts_terms(*accepts, cx);
    ///         });
    ///         let fields = form.fields().map(|field| {
    ///             let error = div().text_color(red()).children(field.error());
    ///             div().child(field.input()).child(error)
    ///         });
    ///         page.child(form.text(FormString::Heading))
    ///             .children(fields)
    ///             .child(
    ///                 Toggle::checkbox("terms", form.accepts_terms())
    ///                     .focus_handle(form.terms_focus())
    ///                     .on_change(accept)
    ///                     .child(form.terms()),
    ///             )
    ///             .children(form.terms_error())
    ///             .children(form.problem())
    ///             .child(
    ///                 Button::new("submit")
    ///                     .bg(green())
    ///                     .on_click(cx.listener(|form, _, window, cx| form.submit(window, cx)))
    ///                     .child(form.text(FormString::Submit)),
    ///             )
    ///     }));
    /// }
    /// ```
    pub view: Option<CustomView<SubscriptionForm>>,
}

impl SubscriptionOptions {
    pub fn new(channels: FormChannels, text: Translations<FormText>) -> Self {
        Self {
            channels,
            size: FormSize::default(),
            text,
            theme: Theme::default(),
            view: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FormSize {
    /// The button stands beside the field, unless there are two fields or a list of countries.
    #[default]
    Small,
    /// Everything on a row of its own, with larger text.
    Large,
}

/// The addresses that a form registers.
#[derive(Clone)]
pub enum FormChannels {
    Email(EmailChannel),
    Sms(SmsChannel),
    /// Two fields, of which the user fills at least one.
    Both(EmailChannel, SmsChannel),
}

/// What submitting an email address agrees to.
#[derive(Clone)]
pub struct EmailChannel {
    pub commercial: CommercialOptIn,
    pub transactional: bool,
    /// Whether the user agrees to Airship recording that an email was opened. `None` leaves it
    /// to the setting of the project, or to what the user chose before.
    pub open_tracking: Option<bool>,
    /// The same for clicks on links in an email.
    pub click_tracking: Option<bool>,
}

impl Default for EmailChannel {
    fn default() -> Self {
        Self {
            commercial: CommercialOptIn::Single,
            transactional: true,
            open_tracking: None,
            click_tracking: None,
        }
    }
}

/// How the user opts in to commercial email.
#[derive(Clone)]
pub enum CommercialOptIn {
    /// The form does not ask for it.
    None,
    /// Submitting the form is enough.
    Single,
    /// Airship sends an email that the user has to confirm.
    Double {
        /// Personalizes that email.
        properties: Option<PropertiesProvider>,
    },
}

/// Finds the properties of a confirmation email, right before an address is registered.
pub type PropertiesProvider =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Map<String, Value>>> + Send + Sync>;

impl EmailChannel {
    pub(crate) fn is_double_opt_in(&self) -> bool {
        matches!(self.commercial, CommercialOptIn::Double { .. })
    }

    pub(crate) async fn options(&self, now_ms: i64) -> Result<EmailOptions> {
        let tracking = |agreed| match agreed {
            true => TrackingConsent::OptedIn(now_ms),
            false => TrackingConsent::OptedOut(now_ms),
        };
        let mut options = EmailOptions {
            transactional_opted_in_ms: self.transactional.then_some(now_ms),
            open_tracking: self.open_tracking.map(tracking),
            click_tracking: self.click_tracking.map(tracking),
            ..EmailOptions::default()
        };
        match &self.commercial {
            CommercialOptIn::None => {}
            CommercialOptIn::Single => options.commercial = CommercialConsent::OptedIn(now_ms),
            CommercialOptIn::Double { properties } => {
                options.commercial = CommercialConsent::DoubleOptIn;
                if let Some(properties) = properties {
                    options.properties = properties().await?;
                }
            }
        }
        Ok(options)
    }
}

/// Where text messages come from and who can receive them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmsChannel {
    /// The number that the app sends from, as set up with Airship.
    pub sender: String,
    /// Countries whose numbers can be typed without the calling code. The user picks one if
    /// there are several. Without any, the user has to type the full number.
    pub countries: Vec<Country>,
}

impl SmsChannel {
    pub fn new(sender: impl Into<String>) -> Self {
        Self {
            sender: sender.into(),
            countries: Vec::new(),
        }
    }

    pub fn country(mut self, country: Country) -> Self {
        self.countries.push(country);
        self
    }
}
