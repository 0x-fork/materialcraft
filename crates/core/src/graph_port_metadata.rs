use serde::{Deserialize, Serialize};

use crate::{ComponentUsage, UsageBinding};

/// Authored interface settings of a graph input or output node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphPortMetadata {
    pub usages: Vec<UsageBinding>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub visible_if: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widget: Option<crate::GraphInputWidget>,
}

impl GraphPortMetadata {
    /// Selecting a usage explicitly also distinguishes Any from an empty or unrecognized assignment.
    pub fn set_first_usage(&mut self, index: u32) {
        let name = ComponentUsage::from_index(index).id.to_owned();
        if let Some(first) = self.usages.first_mut() {
            first.name = name;
        } else {
            self.usages.push(UsageBinding { name, components: Some("RGBA".into()), color_space: None });
        }
    }
}
