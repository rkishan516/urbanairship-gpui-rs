use std::{fmt, str::FromStr, sync::Arc};

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::{
    emitter::{Emitter, EventStream},
    error::{Error, Result},
    privacy::{PrivacyManager, PrivacyObservation},
    storage::{Storage, StorageExt},
};

const KEY: &str = "locale";

/// A language with an optional country, written `en` or `en-US`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Locale {
    language: String,
    country: Option<String>,
}

impl Locale {
    /// Lowercase.
    pub fn language(&self) -> &str {
        &self.language
    }

    /// Uppercase.
    pub fn country(&self) -> Option<&str> {
        self.country.as_deref()
    }

    /// The language of the user interface. On Windows the country is the one of the regional
    /// format, where that is for the same language.
    pub fn system() -> Self {
        sys_locale::get_locale()
            .and_then(|tag| tag.parse().ok())
            .unwrap_or(Self {
                language: "en".to_owned(),
                country: None,
            })
            .in_region_of(regional_format())
    }

    /// Edge and WebView2 choose the locale of `Intl` this way.
    fn in_region_of(mut self, format: Option<Self>) -> Self {
        if let Some(Self { language, country }) = format
            && language == self.language
            && country.is_some()
        {
            self.country = country;
        }
        self
    }
}

#[cfg(windows)]
fn regional_format() -> Option<Locale> {
    let format = windows_registry::CURRENT_USER.open(r"Control Panel\International");
    format.ok()?.get_string("LocaleName").ok()?.parse().ok()
}

#[cfg(not(windows))]
fn regional_format() -> Option<Locale> {
    None
}

impl FromStr for Locale {
    type Err = Error;

    fn from_str(tag: &str) -> Result<Self> {
        let mut parts = tag.split(['-', '_', '.', '@']);
        let language = parts
            .next()
            .and_then(parse_language)
            .ok_or_else(|| Error::InvalidValue(format!("invalid locale {tag:?}")))?;
        let country = parts.find_map(parse_country);
        Ok(Self { language, country })
    }
}

fn is_alpha(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_alphabetic())
}

fn parse_language(text: &str) -> Option<String> {
    ((2..=3).contains(&text.len()) && is_alpha(text)).then(|| text.to_ascii_lowercase())
}

fn parse_country(text: &str) -> Option<String> {
    (text.len() == 2 && is_alpha(text)).then(|| text.to_ascii_uppercase())
}

impl TryFrom<String> for Locale {
    type Error = Error;

    fn try_from(value: String) -> Result<Self> {
        value.parse()
    }
}

impl From<Locale> for String {
    fn from(value: Locale) -> Self {
        value.to_string()
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.language)?;
        match &self.country {
            Some(country) => write!(f, "-{country}"),
            None => Ok(()),
        }
    }
}

/// The parts the host chose. A missing one comes from the system.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Choice {
    language: Option<String>,
    country: Option<String>,
}

struct Inner {
    storage: Arc<dyn Storage>,
    privacy: PrivacyManager,
    system: Locale,
    choice: RwLock<Choice>,
    changes: Emitter<Locale>,
}

impl Inner {
    /// Without the consent to data collection only a document that is there already is written.
    fn save(&self, choice: &Choice) -> Result<()> {
        if *choice == Choice::default() {
            return self.storage.remove(KEY);
        }
        if self.privacy.chosen().is_empty() && self.storage.get(KEY)?.is_none() {
            return Ok(());
        }
        self.storage.write(KEY, choice)
    }
}

/// The locale used for targeting and content. The host may override the language, the country, or
/// both. A part without an override follows the system.
#[derive(Clone)]
pub struct LocaleManager {
    inner: Arc<Inner>,
    /// Stores a choice from before the consent once the consent is there.
    _consent: Arc<PrivacyObservation>,
}

impl LocaleManager {
    pub fn new(
        storage: Arc<dyn Storage>,
        system: Locale,
        privacy: &PrivacyManager,
    ) -> Result<Self> {
        let choice = storage.read(KEY)?.unwrap_or_default();
        let inner = Arc::new(Inner {
            storage,
            privacy: privacy.clone(),
            system,
            choice: RwLock::new(choice),
            changes: Emitter::default(),
        });
        let consent = privacy.observe({
            let inner = inner.clone();
            move |_| {
                if let Err(error) = inner.save(&inner.choice.read()) {
                    tracing::warn!(%error, "could not store the locale");
                }
            }
        });
        Ok(Self {
            inner,
            _consent: Arc::new(consent),
        })
    }

    pub fn get(&self) -> Locale {
        self.resolve(&self.inner.choice.read())
    }

    /// Overrides the language, and the country if `locale` has one. The country stays as it is
    /// otherwise.
    pub fn set(&self, locale: Locale) -> Result<()> {
        self.change(|choice| {
            choice.language = Some(locale.language);
            choice.country = locale.country.or(choice.country.take());
        })
    }

    /// Overrides the language alone, such as `en`. `None` returns to the system's.
    pub fn set_language(&self, language: Option<&str>) -> Result<()> {
        let language = parse_part(language, parse_language)?;
        self.change(|choice| choice.language = language)
    }

    /// Overrides the country alone, such as `US`. `None` returns to the system's.
    pub fn set_country(&self, country: Option<&str>) -> Result<()> {
        let country = parse_part(country, parse_country)?;
        self.change(|choice| choice.country = country)
    }

    /// Returns to the system locale.
    pub fn clear(&self) -> Result<()> {
        self.change(|choice| *choice = Choice::default())
    }

    pub fn changes(&self) -> EventStream<Locale> {
        self.inner.changes.subscribe()
    }

    fn resolve(&self, choice: &Choice) -> Locale {
        let system = &self.inner.system;
        Locale {
            language: (choice.language.as_ref())
                .unwrap_or(&system.language)
                .clone(),
            country: choice.country.as_ref().or(system.country.as_ref()).cloned(),
        }
    }

    fn change(&self, edit: impl FnOnce(&mut Choice)) -> Result<()> {
        let mut choice = self.inner.choice.write();
        let mut edited = choice.clone();
        edit(&mut edited);
        self.inner.save(&edited)?;
        let before = self.resolve(&choice);
        let after = self.resolve(&edited);
        *choice = edited;
        if before != after {
            self.inner.changes.emit(after);
        }
        Ok(())
    }
}

fn parse_part(
    text: Option<&str>,
    parse: impl FnOnce(&str) -> Option<String>,
) -> Result<Option<String>> {
    text.map(|text| {
        parse(text).ok_or_else(|| Error::InvalidValue(format!("invalid locale part {text:?}")))
    })
    .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_country_is_the_one_of_a_regional_format_in_the_same_language() {
        for (interface, format, expected) in [
            ("en-US", Some("en-IN"), "en-IN"),
            ("en", Some("en-IN"), "en-IN"),
            ("en-US", Some("en-US"), "en-US"),
            ("en-US", Some("de-DE"), "en-US"),
            ("en-US", Some("en-150"), "en-US"),
            ("en-US", Some("en"), "en-US"),
            ("en-US", None, "en-US"),
        ] {
            let interface: Locale = interface.parse().unwrap();
            let format = format.map(|tag| tag.parse().unwrap());
            let locale = interface.clone().in_region_of(format.clone());
            assert_eq!(locale.to_string(), expected, "{interface} with {format:?}");
        }
    }
}
