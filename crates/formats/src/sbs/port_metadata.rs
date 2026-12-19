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
    let usage = node.params.get("usage");
    let index = match usage {
        None => default,
        Some(Value::Enum(index)) => *index,
        Some(value) => value.as_i32().map_or(ComponentUsage::ANY_INDEX, |index| index.max(0) as u32),
    };
    let name = ComponentUsage::from_index(index).id;
    let space = match node.params.get("usage_color_space") {
        Some(Value::Text(space)) => Some(space.as_str()),
        _ => None,
    };
    let metadata = node.port_metadata.as_deref();
    let rows = metadata.map_or(&[][..], |data| data.usages.as_slice());
    if let Some((first, rest)) = rows.split_first() {
        out.push_str("<usages>");
        // An unrecognized semantic still appears as Any in the single-usage control.
        let first_name = if ComponentUsage::index(&first.name) == index { &first.name } else { name };
        write_row(out, first_name, first.components.as_deref(), space);
        for row in rest {
            write_row(out, &row.name, row.components.as_deref(), row.color_space.as_deref());
        }
        out.push_str("</usages>");
    } else if metadata.is_none() || index != ComponentUsage::ANY_INDEX || space.is_some() {
        out.push_str("<usages>");
        write_row(out, name, Some("RGBA"), space);
        out.push_str("</usages>");
    }
    if let Some(condition) = metadata.map(|data| &data.visible_if).filter(|value| !value.is_empty()) {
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
