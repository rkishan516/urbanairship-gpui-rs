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
    /// Shown in place of the contact's addresses when only they could not be loaded.
    pub addresses_failed: SharedString,
    /// Shown when a button did not work.
    pub action_failed: SharedString,
    pub dismiss: SharedString,
    /// Closes a dialog, unless the preference center has its own word for it.
    pub cancel: SharedString,
    /// Removes an address, unless the preference center has its own word for it.
    pub remove: SharedString,
    /// Names the field for a new email address, unless the preference center does.
    pub email: SharedString,
    /// Names the field for a new phone number, unless the preference center does.
    pub phone: SharedString,
    /// Names the choice of a country, unless the preference center does.
    pub country: SharedString,
    /// Shown when an address cannot be right, unless the preference center has its own words.
    pub invalid_address: SharedString,
    /// Read out in place of the asterisks that hide a part of an address.
    pub hidden: SharedString,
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
            addresses_failed: "This list could not be loaded.".into(),
            action_failed: "That did not work. Please try again.".into(),
            dismiss: "Dismiss".into(),
            cancel: "Cancel".into(),
            remove: "Remove".into(),
            email: "Email address".into(),
            phone: "Phone number".into(),
            country: "Country".into(),
            invalid_address: "That is not a valid address. Please check it.".into(),
            hidden: "hidden".into(),
        }
    }
}
