use gpui::SharedString;

/// The words that do not come from the preference center itself. Replace them to translate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreferenceCenterText {
    pub loading: SharedString,
    pub load_failed: SharedString,
    /// Shown when no preference center has the wanted id.
    pub not_found: SharedString,
    pub retry: SharedString,
    /// Shown when the center has nothing to choose at the moment.
    pub empty: SharedString,
    /// Shown above the names of the items that went back.
    pub save_failed: SharedString,
    /// Shown when the button of an alert did not work.
    pub action_failed: SharedString,
    pub dismiss: SharedString,
}

impl Default for PreferenceCenterText {
    fn default() -> Self {
        Self {
            loading: "Loading preferences".into(),
            load_failed: "Your preferences could not be loaded. Please try again.".into(),
            not_found: "These preferences are not available right now.".into(),
            retry: "Try again".into(),
            empty: "There is nothing to choose here right now.".into(),
            save_failed: "Your change could not be saved and was undone.".into(),
            action_failed: "That did not work. Please try again.".into(),
            dismiss: "Dismiss".into(),
        }
    }
}
