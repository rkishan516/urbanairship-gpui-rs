//! The words on screen, in English and French unless the app brings its own.

use std::collections::BTreeMap;

use gpui::SharedString;

use crate::i18n::BuiltIn;

/// The texts of a subscription form in one language.
///
/// Only the terms are required. [`FormText::set`] replaces any of the built-in texts, which
/// exist in English and French. Other languages fall back to English word by word.
#[derive(Clone, Debug, PartialEq)]
pub struct FormText {
    pub(crate) terms: SharedString,
    pub(crate) own: BTreeMap<FormString, SharedString>,
}

impl FormText {
    /// `terms` is what the user agrees to. It may hold HTML links, line breaks, bold, italic
    /// and underlined text.
    pub fn new(terms: impl Into<SharedString>) -> Self {
        Self {
            terms: terms.into(),
            own: BTreeMap::new(),
        }
    }

    pub fn set(mut self, string: FormString, text: impl Into<SharedString>) -> Self {
        self.own.insert(string, text.into());
        self
    }
}

/// A text of a subscription form that an app can replace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FormString {
    Heading,
    /// Below the form, with the same markup as the terms. Empty by default.
    Footer,
    /// The address of an image above the form. Empty by default.
    BannerUrl,
    /// Also the name of the field for assistive technology.
    EmailPlaceholder,
    /// Also the name of the field for assistive technology.
    PhonePlaceholder,
    /// Names the choice of countries for assistive technology.
    Country,
    Submit,
    /// On the submit button while the server is asked.
    Submitting,
    /// Names the button that closes a modal.
    Close,
    InvalidEmail,
    InvalidPhone,
    /// When a form for both kinds of address is submitted without any.
    MissingAddress,
    TermsRequired,
    /// When the server refuses an address that looked right.
    Refused,
    /// When the server cannot be reached or is overloaded.
    Unreachable,
    /// When registration fails for another reason.
    Failed,
    SuccessHeading,
    SuccessMessage,
    /// Instead of the success message when an email address still has to be confirmed.
    ConfirmMessage,
}

impl BuiltIn for FormString {
    fn built_in(self, language: &str) -> &'static str {
        let (english, french) = match self {
            Self::Heading => ("Stay in touch", "Restons en contact"),
            Self::Footer | Self::BannerUrl => ("", ""),
            Self::EmailPlaceholder => ("Email address", "Adresse e-mail"),
            Self::PhonePlaceholder => ("Phone number", "Numéro de téléphone"),
            Self::Country => ("Country", "Pays"),
            Self::Submit => ("Sign up", "S'inscrire"),
            Self::Submitting => ("Signing up", "Inscription"),
            Self::Close => ("Close", "Fermer"),
            Self::InvalidEmail => (
                "Enter an email address like name@example.com.",
                "Saisissez une adresse e-mail comme nom@example.com.",
            ),
            Self::InvalidPhone => (
                "Enter a complete phone number.",
                "Saisissez un numéro de téléphone complet.",
            ),
            Self::MissingAddress => (
                "Enter an email address or a phone number.",
                "Saisissez une adresse e-mail ou un numéro de téléphone.",
            ),
            Self::TermsRequired => (
                "Accept the terms to continue.",
                "Acceptez les conditions pour continuer.",
            ),
            Self::Refused => (
                "This was not accepted. Check it for typing mistakes.",
                "Refusé. Vérifiez votre saisie.",
            ),
            Self::Unreachable => (
                "The server cannot be reached. Check your connection and try again.",
                "Le serveur est injoignable. Vérifiez votre connexion et réessayez.",
            ),
            Self::Failed => (
                "That did not work. Try again in a few minutes.",
                "L'inscription a échoué. Réessayez dans quelques minutes.",
            ),
            Self::SuccessHeading => ("You are signed up", "Vous êtes inscrit"),
            Self::SuccessMessage => (
                "You will hear from us soon.",
                "Vous aurez bientôt de nos nouvelles.",
            ),
            Self::ConfirmMessage => (
                "Open the email we sent you to confirm your address.",
                "Ouvrez l'e-mail que nous vous avons envoyé pour confirmer votre adresse.",
            ),
        };
        choose(language, english, french)
    }
}

/// The texts of an opt-in prompt in one language, built in for English and French.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PromptText {
    pub(crate) own: BTreeMap<PromptString, SharedString>,
}

impl PromptText {
    pub fn set(mut self, string: PromptString, text: impl Into<SharedString>) -> Self {
        self.own.insert(string, text.into());
        self
    }
}

/// A text of an opt-in prompt that an app can replace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PromptString {
    /// Also the name of a bell for assistive technology.
    Title,
    Message,
    Accept,
    Deny,
}

impl BuiltIn for PromptString {
    fn built_in(self, language: &str) -> &'static str {
        let (english, french) = match self {
            Self::Title => ("Turn on notifications?", "Activer les notifications ?"),
            Self::Message => (
                "Hear about news and offers as they happen.",
                "Recevez nos actualités et nos offres en direct.",
            ),
            Self::Accept => ("Turn on", "Activer"),
            Self::Deny => ("Not now", "Plus tard"),
        };
        choose(language, english, french)
    }
}

fn choose(language: &str, english: &'static str, french: &'static str) -> &'static str {
    match language {
        "fr" => french,
        _ => english,
    }
}
