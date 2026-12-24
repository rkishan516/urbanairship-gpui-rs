//! Changes to tags, attributes and subscription lists that a payload asks for.

use airship_channel::{AttributeValue, Channel, Contact, Scope};
use airship_core::{Result, privacy::Feature, privacy::PrivacyManager};
use airship_push::ActionSubject as Subject;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum AudienceChange {
    Tags {
        subject: Subject,
        add: bool,
        group: String,
        tags: Vec<String>,
    },
    /// Removes the attribute if there is no value.
    Attribute {
        subject: Subject,
        name: String,
        value: Option<AttributeValue>,
    },
    ChannelList {
        list_id: String,
        subscribe: bool,
    },
    ContactList {
        list_id: String,
        subscribe: bool,
        scope: Scope,
    },
}

#[derive(Clone)]
pub(crate) struct Audience {
    channel: Channel,
    contact: Contact,
    privacy: PrivacyManager,
}

impl Audience {
    pub fn new(channel: Channel, contact: Contact, privacy: PrivacyManager) -> Self {
        Self {
            channel,
            contact,
            privacy,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.privacy.is_enabled(Feature::TagsAndAttributes)
    }

    /// Applies what can be applied. Returns the first failure.
    pub fn apply(&self, changes: Vec<AudienceChange>) -> Result<()> {
        let mut outcome = Ok(());
        for change in changes {
            if let Err(error) = self.apply_one(change) {
                tracing::warn!(%error, "a tag, attribute or subscription change was not made");
                outcome = outcome.and(Err(error));
            }
        }
        outcome
    }

    fn apply_one(&self, change: AudienceChange) -> Result<()> {
        match change {
            AudienceChange::Tags {
                subject,
                add,
                group,
                tags,
            } => {
                let editor = match subject {
                    Subject::Channel => self.channel.edit_tags(),
                    Subject::Contact => self.contact.edit_tags(),
                };
                if add {
                    editor.add(&group, tags).apply()
                } else {
                    editor.remove(&group, tags).apply()
                }
            }
            AudienceChange::Attribute {
                subject,
                name,
                value,
            } => {
                let editor = match subject {
                    Subject::Channel => self.channel.edit_attributes(),
                    Subject::Contact => self.contact.edit_attributes(),
                };
                match value {
                    Some(value) => editor.set(&name, value).apply(),
                    None => editor.remove(&name).apply(),
                }
            }
            AudienceChange::ChannelList { list_id, subscribe } => {
                let editor = self.channel.subscriptions().edit();
                if subscribe {
                    editor.subscribe(&list_id).apply()
                } else {
                    editor.unsubscribe(&list_id).apply()
                }
            }
            AudienceChange::ContactList {
                list_id,
                subscribe,
                scope,
            } => {
                let editor = self.contact.subscriptions().edit();
                if subscribe {
                    editor.subscribe(&list_id, scope).apply()
                } else {
                    editor.unsubscribe(&list_id, scope).apply()
                }
            }
        }
    }
}
