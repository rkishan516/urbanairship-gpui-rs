//! The words on screen, in English and French unless the app brings its own.
//!
//! The Web SDK puts most of these texts into the page as HTML, so they are read as HTML here:
//! links, bold, italic and underlined text, line breaks, paragraphs, lists, headings, small
//! text, code, inline colours and sizes, and character references. A tag that is not known
//! shows its text. Placeholders, the names for assistive technology and the address of the
//! banner are plain text, as on the web.

use std::collections::BTreeMap;

use gpui::SharedString;

use crate::i18n::BuiltIn;

/// The texts of a subscription form in one language.
///
/// Only the terms are required. [`FormText::set`] replaces any of the built-in texts, which
/// exist in English and French. Other languages fall back to English word by word.
///
/// As in the Web SDK, a form has a heading, a footer, a banner and a message under the success
/// heading only when the app gives them.
#[derive(Clone, Debug, PartialEq)]
pub struct FormText {
    pub(crate) terms: SharedString,
    pub(crate) own: BTreeMap<FormString, SharedString>,
}

impl FormText {
    /// `terms` is what the user agrees to. It is read as HTML and should link to the terms and
    /// conditions.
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
    /// Above the form. Empty by default, and then the form has no heading.
    Heading,
    /// Below the form. Empty by default.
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
    /// Under the success heading. Empty by default, and then only the heading shows.
    SuccessMessage,
    /// Instead of the success message when an email address still has to be confirmed. The
    /// Web SDK has no such text. Empty by default, and then the success message shows.
    ConfirmMessage,
}

impl BuiltIn for FormString {
    fn built_in(self, language: &str) -> &'static str {
        let (english, french) = match self {
            // The Web SDK leaves these out unless the app gives them.
            Self::Heading
            | Self::Footer
            | Self::BannerUrl
            | Self::SuccessMessage
            | Self::ConfirmMessage => ("", ""),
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
