//! What the user chose, and how much of it is saved.

use airship_remote::preference_center::{
    ConditionState, ContactLists, PreferenceCenterState, SubscriptionEdit, Toggle,
};

#[derive(Clone, Debug, PartialEq)]
struct Choice {
    toggle: Toggle,
    on: bool,
}

/// Keeps the user's choices on screen while they are saved, one batch at a time.
///
/// Edits are worked out when a batch leaves, not when the user chooses, because one toggle can
/// need different edits depending on what is saved by then.
pub(crate) struct Ledger {
    saved: PreferenceCenterState,
    /// A batch is on its way, even if `in_flight` holds nothing that still matters.
    saving: bool,
    in_flight: Vec<Choice>,
    queued: Vec<Choice>,
    /// Saved since the current load began, so that load may bring lists from before them.
    saved_during_load: Vec<Choice>,
    shown: PreferenceCenterState,
}

impl Ledger {
    pub(crate) fn new(saved: PreferenceCenterState) -> Self {
        Self {
            shown: saved.clone(),
            saved,
            saving: false,
            in_flight: Vec::new(),
            queued: Vec::new(),
            saved_during_load: Vec::new(),
        }
    }

    /// The saved state with every pending choice on top.
    pub(crate) fn shown(&self) -> &PreferenceCenterState {
        &self.shown
    }

    pub(crate) fn choose(&mut self, toggle: Toggle, on: bool) {
        self.queued.retain(|earlier| earlier.toggle != toggle);
        self.queued.push(Choice { toggle, on });
        self.reshow();
    }

    pub(crate) fn set_conditions(&mut self, conditions: ConditionState) {
        self.saved.set_conditions(conditions);
        self.reshow();
    }

    /// Forgets what the former contact chose. What it chose for this installation stays.
    pub(crate) fn contact_changed(&mut self) {
        for choices in [
            &mut self.in_flight,
            &mut self.queued,
            &mut self.saved_during_load,
        ] {
            choices.retain(|choice| matches!(choice.toggle, Toggle::Channel { .. }));
        }
        self.saved.set_contact_lists(ContactLists::new());
        self.reshow();
    }

    pub(crate) fn load_began(&mut self) {
        self.saved_during_load.clear();
    }

    /// Takes a freshly loaded state without losing a choice it does not know of yet.
    pub(crate) fn load_finished(&mut self, loaded: PreferenceCenterState) {
        self.saved = loaded;
        apply(
            &mut self.saved,
            &std::mem::take(&mut self.saved_during_load),
        );
        self.reshow();
    }

    /// The next batch to save, unless one is already on its way or there is nothing to do.
    pub(crate) fn begin_save(&mut self) -> Option<Vec<SubscriptionEdit>> {
        if self.saving || self.queued.is_empty() {
            return None;
        }
        self.saving = true;
        self.in_flight = std::mem::take(&mut self.queued);
        Some(apply(&mut self.saved.clone(), &self.in_flight))
    }

    pub(crate) fn save_succeeded(&mut self) {
        self.saving = false;
        let batch = std::mem::take(&mut self.in_flight);
        apply(&mut self.saved, &batch);
        self.saved_during_load.extend(batch);
        self.reshow();
    }

    /// Drops the batch and returns the toggles that went back on screen because of it.
    pub(crate) fn save_failed(&mut self) -> Vec<Toggle> {
        self.saving = false;
        let batch = std::mem::take(&mut self.in_flight);
        self.reshow();
        batch
            .into_iter()
            .filter(|choice| {
                let chosen_again = self
                    .queued
                    .iter()
                    .any(|later| later.toggle == choice.toggle);
                !chosen_again && self.shown.is_on(&choice.toggle) != choice.on
            })
            .map(|choice| choice.toggle)
            .collect()
    }

    fn reshow(&mut self) {
        self.shown = self.saved.clone();
        apply(&mut self.shown, &self.in_flight);
        apply(&mut self.shown, &self.queued);
    }
}

fn apply(state: &mut PreferenceCenterState, choices: &[Choice]) -> Vec<SubscriptionEdit> {
    choices
        .iter()
        .flat_map(|choice| state.set(&choice.toggle, choice.on))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use airship_remote::preference_center::Scope;
    use serde_json::json;

    fn ledger(merge: bool, channel_lists: &[&str]) -> Ledger {
        Ledger::new(state(merge, channel_lists))
    }

    fn state(merge: bool, channel_lists: &[&str]) -> PreferenceCenterState {
        let center = serde_json::from_value(json!({
            "id": "prefs", "options": { "merge_channel_data_to_contact": merge }
        }))
        .unwrap();
        let mut state = PreferenceCenterState::new(center);
        state.set_channel_lists(channel_lists.iter().map(ToString::to_string));
        state
    }

    fn list(id: &str) -> Toggle {
        Toggle::Channel { list_id: id.into() }
    }

    fn edit(id: &str, subscribe: bool) -> SubscriptionEdit {
        SubscriptionEdit::Channel {
            list_id: id.into(),
            subscribe,
        }
    }

    #[test]
    fn only_one_batch_is_on_its_way_and_the_next_holds_the_last_choices() {
        let mut ledger = ledger(false, &[]);
        ledger.choose(list("a"), true);
        assert_eq!(ledger.begin_save(), Some(vec![edit("a", true)]));

        for on in [false, true, false] {
            ledger.choose(list("a"), on);
        }
        ledger.choose(list("b"), true);
        assert_eq!(ledger.begin_save(), None);

        ledger.save_succeeded();
        assert_eq!(
            ledger.begin_save(),
            Some(vec![edit("a", false), edit("b", true)])
        );
        ledger.save_succeeded();
        assert_eq!(ledger.begin_save(), None);
        assert!(!ledger.shown().is_on(&list("a")));
        assert!(ledger.shown().is_on(&list("b")));
    }

    #[test]
    fn a_failed_batch_goes_back_except_where_the_user_chose_again() {
        let mut ledger = ledger(false, &["kept"]);
        ledger.choose(list("a"), true);
        ledger.choose(list("b"), true);
        ledger.choose(list("kept"), true);
        ledger.begin_save();
        ledger.choose(list("b"), true);

        assert_eq!(ledger.save_failed(), [list("a")]);
        assert!(!ledger.shown().is_on(&list("a")));
        assert!(ledger.shown().is_on(&list("b")));
        assert_eq!(ledger.begin_save(), Some(vec![edit("b", true)]));
    }

    #[test]
    fn a_load_keeps_choices_that_are_pending_or_were_saved_while_it_ran() {
        let mut ledger = ledger(false, &[]);
        ledger.load_began();
        ledger.choose(list("saved"), true);
        ledger.begin_save();
        ledger.save_succeeded();
        ledger.choose(list("sending"), true);
        ledger.begin_save();
        ledger.choose(list("queued"), true);

        ledger.load_finished(state(false, &["elsewhere"]));

        for id in ["saved", "sending", "queued", "elsewhere"] {
            assert!(ledger.shown().is_on(&list(id)), "{id}");
        }
        ledger.save_failed();
        assert!(!ledger.shown().is_on(&list("sending")));
    }

    #[test]
    fn a_later_load_replaces_what_was_saved_before_it_began() {
        let mut ledger = ledger(false, &[]);
        ledger.choose(list("a"), true);
        ledger.begin_save();
        ledger.save_succeeded();
        ledger.load_began();
        ledger.load_finished(state(false, &[]));
        assert!(!ledger.shown().is_on(&list("a")));
    }

    #[test]
    fn edits_follow_what_is_saved_when_the_batch_leaves() {
        // The contact toggle is on only through the channel, so switching it off takes two edits,
        // but only as long as the channel is still subscribed.
        let contact = Toggle::Contact {
            list_id: "a".into(),
            scopes: [Scope::App].into(),
        };
        let off = SubscriptionEdit::Contact {
            list_id: "a".into(),
            scopes: [Scope::App].into(),
            subscribe: false,
        };
        let mut merged = ledger(true, &["a"]);
        merged.choose(contact.clone(), false);
        assert_eq!(
            merged.begin_save(),
            Some(vec![off.clone(), edit("a", false)])
        );

        let mut reloaded = ledger(true, &["a"]);
        reloaded.choose(contact, false);
        let mut fresh = state(true, &[]);
        fresh.set_contact_lists(ContactLists::from([("a".into(), [Scope::App].into())]));
        reloaded.load_finished(fresh);
        assert_eq!(reloaded.begin_save(), Some(vec![off]));
    }
}
