use crate::state::Prefs;

/// The staged preferences and shortcut overrides the open window edits until OK or Apply.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Draft {
    /// The staged preferences.
    pub(super) prefs: Prefs,
    /// The staged shortcut overrides.
    pub(super) overrides: craft_keymap::Overrides,
    /// The committed preferences the draft started from, which tell the user's edits apart.
    pub(super) base_prefs: Prefs,
    /// The committed shortcut overrides the draft started from.
    pub(super) base_overrides: craft_keymap::Overrides,
}

impl Draft {
    /// A draft equal to the committed `prefs` and `overrides`.
    pub(super) fn of(prefs: &Prefs, overrides: &craft_keymap::Overrides) -> Draft {
        Draft { prefs: prefs.clone(), overrides: overrides.clone(), base_prefs: prefs.clone(), base_overrides: overrides.clone() }
    }

    /// Whether the user changed anything in the draft.
    pub(super) fn edited(&self) -> bool {
        self.prefs != self.base_prefs || self.overrides != self.base_overrides
    }

    /// `committed` with the fields the user changed in the draft, so Apply keeps what a command changed meanwhile in
    /// the fields the user left alone. A field both changed takes the draft's value.
    pub(super) fn merged_prefs(&self, committed: &Prefs) -> Prefs {
        use serde_json::Value;
        let values = (serde_json::to_value(&self.base_prefs), serde_json::to_value(&self.prefs), serde_json::to_value(committed));
        let (Ok(Value::Object(base)), Ok(Value::Object(draft)), Ok(Value::Object(mut merged))) = values else { return self.prefs.clone() };
        for (key, value) in draft {
            if base.get(&key) != Some(&value) {
                merged.insert(key, value);
            }
        }
        serde_json::from_value(Value::Object(merged)).unwrap_or_else(|_| self.prefs.clone())
    }
}

/// What the open Preferences window keeps between frames (the open page is `UiState::preferences_page`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct State {
    /// The Shortcuts page's search over command names.
    pub(super) shortcut_search: String,
    /// The Shortcuts page's search over keys.
    pub(super) shortcut_key_search: String,
    /// The Shortcuts page lists only entries with a shortcut.
    pub(super) only_assigned: bool,
    /// The library entry whose shortcut field waits for keys.
    pub(super) capturing: Option<String>,
    /// The staged copy, while the window is open.
    pub(super) draft: Option<Draft>,
    /// The framework preferences window's own state.
    pub(super) window: craft_ui::patterns::preferences::PreferencesState,
}
