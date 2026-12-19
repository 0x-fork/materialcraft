use serde::{Deserialize, Serialize};

use crate::ValueType;

/// The editor declared for an input type, with its ordered SBS options.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphInputWidget {
    pub value_type: ValueType,
    pub name: String,
    pub options: Vec<(String, String)>,
}
