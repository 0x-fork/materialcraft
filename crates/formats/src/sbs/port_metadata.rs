use materialcraft_core::{ComponentUsage, GraphPortMetadata, Node, UsageBinding, Value};
use roxmltree::Node as XmlNode;
use std::fmt::Write as _;

use super::xml::{child_element, child_value, children_named, xml_escape};

pub(super) fn read(element: XmlNode) -> GraphPortMetadata {
    let usages = child_element(element, "usages")
        .into_iter()
        .flat_map(|usages| children_named(usages, "usage"))
        .map(|row| UsageBinding {
            name: child_value(row, "name").unwrap_or_default().into(),
            components: child_value(row, "components").map(str::to_owned),
            color_space: child_value(row, "colorspace").map(str::to_owned),
        })
        .collect();
    GraphPortMetadata { usages, visible_if: child_value(element, "visibleIf").unwrap_or_default().into(), widget: None }
}

pub(super) fn apply(node: &mut Node, metadata: std::sync::Arc<GraphPortMetadata>) {
    let first = metadata.usages.first();
    let index = first.map_or(ComponentUsage::ANY_INDEX, |row| ComponentUsage::index(&row.name));
    node.params.insert("usage".into(), Value::Enum(index));
    if let Some(space) = first.and_then(|row| row.color_space.as_ref()) {
        node.params.insert("usage_color_space".into(), Value::Text(space.clone()));
    }
    node.port_metadata = Some(metadata);
}

pub(super) fn write(out: &mut String, node: &Node, default: u32) {
    let rows = node.usage_bindings(default);
    if !rows.is_empty() {
        out.push_str("<usages>");
        for row in &rows {
            write_row(out, &row.name, row.components.as_deref(), row.color_space.as_deref());
        }
        out.push_str("</usages>");
    }
    if let Some(condition) = node.port_metadata.as_ref().map(|data| &data.visible_if).filter(|value| !value.is_empty()) {
        let _ = write!(out, "<visibleIf v=\"{}\"/>", xml_escape(condition));
    }
}

fn write_row(out: &mut String, name: &str, components: Option<&str>, space: Option<&str>) {
    out.push_str("<usage>");
    if let Some(components) = components {
        let _ = write!(out, "<components v=\"{}\"/>", xml_escape(components));
    }
    let _ = write!(out, "<name v=\"{}\"/>", xml_escape(name));
    if let Some(space) = space {
        let _ = write!(out, "<colorspace v=\"{}\"/>", xml_escape(space));
    }
    out.push_str("</usage>");
}
