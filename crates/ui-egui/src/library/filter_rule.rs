//! One condition of a library filter.

use materialcraft_engine::LibraryEntry;
use serde::{Deserialize, Serialize};

use super::{RuleField, RuleMatch, RuleScope};

/// One row of a filter: the kind of entry, the field, the comparison and the value. A filter keeps the entries that
/// pass every one of its rules.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FilterRule {
    /// The kind of entry the rule takes.
    pub scope: RuleScope,
    /// The field it compares.
    pub field: RuleField,
    /// How it compares.
    pub matching: RuleMatch,
    /// What it compares the field with; empty passes every entry of the scope for Contains and Starts with.
    pub value: String,
}

impl FilterRule {
    /// The most characters a rule's value keeps.
    pub const MAX_VALUE: usize = 256;

    /// Whether `entry` passes the rule; `favorite` says whether it is starred.
    pub fn passes(&self, entry: &LibraryEntry, favorite: bool) -> bool {
        if !self.scope.takes(entry, favorite) {
            return false;
        }
        let value: String = self.value.chars().take(Self::MAX_VALUE).collect::<String>().to_lowercase();
        self.matching.passes(&self.field.of(entry).to_lowercase(), &value)
    }
}
