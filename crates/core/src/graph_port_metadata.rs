use serde::{Deserialize, Serialize};

use crate::{ComponentUsage, Node, UsageBinding, Value};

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

impl Node {
    /// Resolve the ordered bindings from either an SBS interface or a legacy single-usage node.
    pub fn usage_bindings(&self, default: u32) -> Vec<UsageBinding> {
        let index = self.params.get("usage").map_or(default, |value| match value {
            Value::Enum(i) => *i,
            other => other.as_i32().map_or(ComponentUsage::ANY_INDEX, |i| i.max(0) as u32),
        });
        let space = match self.params.get("usage_color_space") {
            Some(Value::Text(s)) => Some(s.clone()),
            _ => None,
        };
        let mut rows = self.port_metadata.as_ref().map(|m| m.usages.clone()).unwrap_or_default();
        if let Some(first) = rows.first_mut() {
            if ComponentUsage::index(&first.name) != index {
                first.name = ComponentUsage::from_index(index).id.into();
            }
            first.color_space = space;
        } else if self.port_metadata.is_none() || index != ComponentUsage::ANY_INDEX || space.is_some() {
            rows.push(UsageBinding { name: ComponentUsage::from_index(index).id.into(), components: Some("RGBA".into()), color_space: space });
        }
        rows
    }

    /// The first assignment also supplies the channel used by image export and material previews.
    pub fn set_usage_bindings(&mut self, rows: Vec<UsageBinding>) {
        let first = rows.first();
        self.params.insert("usage".into(), Value::Enum(first.map_or(ComponentUsage::ANY_INDEX, |row| ComponentUsage::index(&row.name))));
        if let Some(space) = first.and_then(|row| row.color_space.as_ref()) {
            self.params.insert("usage_color_space".into(), Value::Text(space.clone()));
        } else {
            self.params.remove("usage_color_space");
        }
        std::sync::Arc::make_mut(self.port_metadata.get_or_insert_with(Default::default)).usages = rows;
    }
}
