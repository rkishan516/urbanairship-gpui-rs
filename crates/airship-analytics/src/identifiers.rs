use std::collections::BTreeMap;

use airship_core::{Error, Result};

use crate::{analytics::Analytics, custom_event::check_length};

pub(crate) const KEY: &str = "associated_identifiers";

const MAX_IDENTIFIERS: usize = 20;

pub(crate) type Identifiers = BTreeMap<String, String>;

/// Lists and edits the ids associated with this channel.
#[derive(Clone)]
pub struct AssociatedIdentifiers {
    analytics: Analytics,
}

impl AssociatedIdentifiers {
    pub(crate) fn new(analytics: Analytics) -> Self {
        Self { analytics }
    }

    pub fn list(&self) -> Result<BTreeMap<String, String>> {
        self.analytics.recorder.identifiers()
    }

    /// Nothing changes until [`AssociatedIdentifiersEditor::apply`].
    pub fn edit(&self) -> AssociatedIdentifiersEditor {
        AssociatedIdentifiersEditor {
            analytics: self.analytics.clone(),
            base: None,
            changes: Vec::new(),
        }
    }
}

enum Change {
    Add(String, String),
    Remove(String),
}

/// Collects changes and applies them together.
///
/// `clear` and `set` take effect first wherever they were called. The last of them wins. `add` and
/// `remove` then apply in call order.
#[must_use = "changes are lost unless `apply` is called"]
pub struct AssociatedIdentifiersEditor {
    analytics: Analytics,
    base: Option<Identifiers>,
    changes: Vec<Change>,
}

impl AssociatedIdentifiersEditor {
    pub fn add(mut self, key: impl Into<String>, identifier: impl Into<String>) -> Self {
        self.changes
            .push(Change::Add(key.into(), identifier.into()));
        self
    }

    pub fn remove(mut self, key: impl Into<String>) -> Self {
        self.changes.push(Change::Remove(key.into()));
        self
    }

    pub fn clear(mut self) -> Self {
        self.base = Some(Identifiers::new());
        self
    }

    /// Replaces every identifier.
    pub fn set<K: Into<String>, V: Into<String>>(
        mut self,
        identifiers: impl IntoIterator<Item = (K, V)>,
    ) -> Self {
        let identifiers = identifiers.into_iter();
        self.base = Some(identifiers.map(|(k, v)| (k.into(), v.into())).collect());
        self
    }

    /// Saves the result and reports it. Does nothing when the identifiers stay the same.
    ///
    /// Fails without changing anything when a key or identifier is empty or over 255 characters,
    /// or when more than 20 would be associated.
    pub async fn apply(self) -> Result<()> {
        let Self {
            analytics,
            base,
            changes,
        } = self;
        let now_ms = analytics.now_ms();
        analytics
            .run(move |recorder| {
                recorder.edit_identifiers(|current| edited(current, base, changes), now_ms)
            })
            .await
    }
}

fn edited(
    current: &Identifiers,
    base: Option<Identifiers>,
    changes: Vec<Change>,
) -> Result<Identifiers> {
    let mut identifiers = match base {
        Some(base) => {
            for (key, identifier) in &base {
                check(key, identifier)?;
            }
            base
        }
        None => current.clone(),
    };
    for change in changes {
        match change {
            Change::Add(key, identifier) => {
                check(&key, &identifier)?;
                identifiers.insert(key, identifier);
            }
            Change::Remove(key) => {
                identifiers.remove(&key);
            }
        }
    }
    if identifiers.len() > MAX_IDENTIFIERS {
        return Err(Error::Validation(format!(
            "at most {MAX_IDENTIFIERS} identifiers can be associated"
        )));
    }
    Ok(identifiers)
}

fn check(key: &str, identifier: &str) -> Result<()> {
    for (what, text) in [("identifier key", key), ("identifier", identifier)] {
        if text.is_empty() {
            return Err(Error::InvalidValue(format!("{what} is empty")));
        }
        check_length(what, text)?;
    }
    Ok(())
}
