use std::{collections::BTreeMap, sync::Arc};

use airship_core::Locale;
use gpui::SharedString;

/// Texts by language, with one language for everybody else.
#[derive(Clone, Debug, PartialEq)]
pub struct Translations<T> {
    fallback: (String, T),
    others: BTreeMap<String, T>,
}

impl<T> Translations<T> {
    /// `language` is a tag such as `en` or `pt-BR`. Users get this text when no other fits.
    pub fn new(language: &str, text: T) -> Self {
        Self {
            fallback: (normalized(language), text),
            others: BTreeMap::new(),
        }
    }

    /// Adds a language, or replaces it.
    pub fn with(mut self, language: &str, text: T) -> Self {
        let language = normalized(language);
        if language == self.fallback.0 {
            self.fallback.1 = text;
        } else {
            self.others.insert(language, text);
        }
        self
    }

    /// The best text for `locale` and its language: the exact tag, then the bare language,
    /// then the same language of another country, then the fallback.
    pub(crate) fn pick(&self, locale: &Locale) -> (&str, &T) {
        let tag = normalized(&locale.to_string());
        let language = locale.language();
        let fallback = (self.fallback.0.as_str(), &self.fallback.1);
        let find = |fits: &dyn Fn(&str) -> bool| {
            let others = self.others.iter().map(|(tag, text)| (tag.as_str(), text));
            std::iter::once(fallback)
                .chain(others)
                .find(|(tag, _)| fits(tag))
        };
        let same_language = |other: &str| {
            let rest = other.strip_prefix(language);
            rest.is_some_and(|rest| rest.starts_with('-'))
        };
        find(&|other| other == tag)
            .or_else(|| find(&|other| other == language))
            .or_else(|| find(&same_language))
            .unwrap_or(fallback)
    }
}

fn normalized(tag: &str) -> String {
    tag.to_ascii_lowercase().replace('_', "-")
}

/// Names a text that this crate also has words of its own for.
pub(crate) trait BuiltIn: Copy + Ord {
    /// English if there is none for `language`, a bare language code.
    fn built_in(self, language: &str) -> &'static str;
}

/// The texts of one language, where the built-in ones fill the gaps.
#[derive(Clone)]
pub(crate) struct Strings<K> {
    language: Arc<str>,
    own: BTreeMap<K, SharedString>,
}

impl<K: BuiltIn> Strings<K> {
    pub fn new(language: &str, own: BTreeMap<K, SharedString>) -> Self {
        let language = language.split('-').next().unwrap_or_default();
        Self {
            language: language.into(),
            own,
        }
    }

    pub fn get(&self, key: K) -> SharedString {
        match self.own.get(&key) {
            Some(text) => text.clone(),
            None => key.built_in(&self.language).into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(translations: &Translations<&'static str>, tag: &str) -> &'static str {
        translations.pick(&tag.parse().unwrap()).1
    }

    #[test]
    fn the_closest_language_wins() {
        let texts = Translations::new("en", "english")
            .with("pt_BR", "brazilian")
            .with("fr", "french")
            .with("fr-CA", "canadian");
        assert_eq!(pick(&texts, "fr-CA"), "canadian");
        assert_eq!(pick(&texts, "fr-FR"), "french");
        assert_eq!(pick(&texts, "pt-PT"), "brazilian");
        assert_eq!(pick(&texts, "de-DE"), "english");
        assert_eq!(pick(&texts, "fra"), "english");
    }
}
