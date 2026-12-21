//! Shared graph interface Properties and their ordered usage assignments.
mod metadata_field_edit;
use metadata_field_edit::MetadataFieldEdit;

use super::{caption, node::specific_row, section};
use crate::{MaterialCraftApp, edit_commit, i18n::tr};
use craft_behavior::value::EditEvents;
use craft_behavior::{ColumnKey, ColumnWidth, IconId};
use craft_ui::buttons::{Button, IconButton};
use craft_ui::contract::{
    Bind, CollectionEvent, ColumnSpec, Entry, Props as _, ReorderRule, RowAlign, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing,
};
use craft_ui::display::{Elide, Icon, Text};
use craft_ui::list::ListRow;
use craft_ui::pickers::{ComboBox, Select};
use craft_ui::primitives::IconSpec;
use craft_ui::table::Table;
use craft_ui::text::TextField;
use egui::Ui;
use materialcraft_engine::core::{ComponentUsage, Node, NodeId, UsageBinding};
use serde_json::json;
use std::cell::RefCell;

const COMMAND: &str = "graph.node.port_settings";

/// Read the latest rows so a button click also sees a number or text edit committed on focus loss.
fn current(app: &MaterialCraftApp, id: NodeId) -> Vec<UsageBinding> {
    app.session.graph().ok().and_then(|graph| graph.node(id).ok()).map(Node::usage_bindings).unwrap_or_default()
}

fn edit_row<R: Clone + serde::Serialize, T>(
    app: &mut MaterialCraftApp,
    id: NodeId,
    field: &str,
    rows: &[R],
    index: usize,
    events: &EditEvents<T>,
    change: impl Fn(&mut R, &T),
) {
    if events.is_empty() || index >= rows.len() {
        return;
    }

    let _ = edit_commit::send(app, events, COMMAND, |v| {
        let mut rows = rows.to_vec();
        change(&mut rows[index], v);
        json!({"id":id.0,(field):rows})
    });
}

fn replace(app: &mut MaterialCraftApp, id: NodeId, rows: &[UsageBinding]) {
    edit_commit::run_alone(app, COMMAND, json!({"id":id.0,"usages":rows}));
}

fn label(text: &str, index: usize) -> String {
    if index == 0 { tr(text).into() } else { format!("{} {}", tr(text), index + 1) }
}

pub(super) fn name(app: &mut MaterialCraftApp, ui: &mut Ui, node: &Node, label: &str) {
    caption::caption(ui, label, caption::saved_node(app, node.id).is_some_and(|s| s.label != node.label));
    let edits = TextField::new(label.to_owned(), Bind::given(node.label.clone())).sizing(Sizing::FillWidth).show(ui).events;
    let _ = edit_commit::send(app, &edits, "graph.node.rename", |label| json!({"id":node.id.0,"label":label}));
}

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, node: &Node) {
    let Some(definition) = materialcraft_engine::nodes::find(&node.def) else { return };
    let saved = caption::saved_node(app, node.id).cloned();
    let changed = |key: &str| saved.as_ref().is_some_and(|s| s.params.get(key) != node.params.get(key));
    if node.def != "output" {
        section(ui, "port-specific", tr("Specific parameters"), |ui| {
            if node.def == "input_value" {
                caption::caption(ui, tr("Default value"), changed("default"));
                crate::value_input_editor::default_value(app, ui, node);
            } else if let Some(parameter) = definition.param("default") {
                let id = materialcraft_engine::eval::identifier(node);
                let image = app.session.graph().ok().and_then(|g| g.input_images.get(&id)).cloned();
                super::graph::input_preview(app, ui, materialcraft_engine::GraphTarget::active(&app.session), &id, image.as_ref(), tr("Path"));
                specific_row(app, ui, node, parameter, changed("default"));
            }
        });
    }
    section(ui, "output-attributes", tr("Attributes"), |ui| {
        for key in ["identifier", "description", "label", "user_data", "group"] {
            if key == "label" {
                name(app, ui, node, tr("Label"));
            } else if let Some(param) = definition.param(key) {
                specific_row(app, ui, node, param, changed(key));
            }
        }
    });
    section(ui, "output-integration", tr("Integration attributes"), |ui| {
        for key in ["export_format", "mipmaps"] {
            if let Some(param) = definition.param(key) {
                specific_row(app, ui, node, param, changed(key));
            }
        }
        let rows = node.usage_bindings();
        usages(app, ui, node, &rows);
    });
    section(ui, "output-conditions", tr("Conditions"), |ui| crate::value_input_editor::visibility(app, ui, node));
    if matches!(node.def.as_str(), "input_color" | "input_grayscale") {
        crate::value_input_editor::show(app, ui, node);
    }
    if super::section::with_add(ui, "port-metadata", tr("Metadata"), tr("Add metadata"), |ui| metadata(app, ui, node)) {
        add_metadata(app, node.id);
    }
}

const GRIP: ColumnKey = ColumnKey::new("grip");
const MASK: ColumnKey = ColumnKey::new("components");
const USAGE: ColumnKey = ColumnKey::new("usage");
const SPACE: ColumnKey = ColumnKey::new("space");
const REMOVE: ColumnKey = ColumnKey::new("remove");

fn row_keys(stored: &mut Vec<usize>, count: usize) -> Vec<usize> {
    let mut keys = std::mem::take(stored);
    let mut next = keys.iter().max().copied().unwrap_or(0);
    keys.resize_with(count, || {
        next += 1;
        next
    });

    keys
}

/// Apply a table gesture only to the current rows, after any field that just lost focus has committed.
fn reorder<T>(keys: &mut Vec<usize>, rows: &mut Vec<T>, remove: Option<usize>, events: &[CollectionEvent<usize, craft_ui::list::RowEvent>]) -> bool {
    if let Some(i) = remove.filter(|i| *i < rows.len() && *i < keys.len()) {
        keys.remove(i);
        rows.remove(i);
        return true;
    }

    for event in events {
        if let CollectionEvent::Reorder(edit) = event
            && let Some(moved) = edit.value()
            && let Some(from) = keys.iter().position(|k| k == &moved.key)
            && from < rows.len()
            && moved.to < keys.len().min(rows.len())
        {
            let key = keys.remove(from);
            keys.insert(moved.to, key);
            let row = rows.remove(from);
            rows.insert(moved.to, row);
            return true;
        }
    }
    false
}

fn property_table(name: &str, columns: Vec<ColumnSpec>) -> Table<'static, usize> {
    let headings: Vec<_> = columns.iter().map(|column| (column.key.clone(), column.header.clone())).collect();
    let mut table = Table::new(name.to_owned(), columns).plain_header_menu(true).select(SelectMode::Single).natural_height(true).reorder(ReorderRule::new());
    for (key, heading) in headings {
        table = table.header_field(key, Text::new(heading).role(craft_ui::style::TypeRole::Label).elide(Elide::End), |_| {});
    }
    table
}

fn usages(app: &mut MaterialCraftApp, ui: &mut Ui, node: &Node, rows: &[UsageBinding]) {
    let id = node.id;
    let value_port = node.def == "input_value";
    let mut columns = vec![
        ColumnSpec::new(GRIP, "", ColumnWidth::Controls(1.2)),
        ColumnSpec::new(MASK, tr("Components"), ColumnWidth::fill(1.0)),
        ColumnSpec::new(USAGE, tr("Usage"), ColumnWidth::fill(1.3)),
        ColumnSpec::new(SPACE, tr("Color space"), ColumnWidth::fill(1.1)),
        ColumnSpec::new(REMOVE, "", ColumnWidth::Controls(1.2)),
    ];
    if value_port {
        columns.remove(3);
        columns.remove(1);
    }
    let mut masks: Vec<_> =
        ["", "RGBA", "RGB", "RG", "R", "G", "B", "A"].into_iter().map(|v| Entry::new(v.to_owned(), if v.is_empty() { tr("Unspecified") } else { v })).collect();
    let mut spaces: Vec<_> = ["", "sRGB", "Linear", "Passthru", "SNorm", "DirectX normal", "OpenGL normal", "linear", "raw"]
        .into_iter()
        .map(|v| Entry::new(v.to_owned(), if v.is_empty() { tr("Unspecified") } else { v }))
        .collect();
    let mut semantics: Vec<_> = ComponentUsage::ALL.iter().map(|v| Entry::new(v.id.to_owned(), tr(v.label))).collect();
    semantics.push(Entry::new("custom".into(), tr("Custom")));
    for row in rows {
        for (entries, raw) in [(&mut masks, &row.components), (&mut spaces, &row.color_space)] {
            if let Some(raw) = raw
                && !entries.iter().any(|entry| entry.value() == Some(raw))
            {
                entries.push(Entry::new(raw.clone(), raw.clone()));
            }
        }
    }

    let mut keys = row_keys(&mut app.controls_for(id).usage_keys, rows.len());
    let source = craft_behavior::keyed(&keys, |key| *key);
    let edits = RefCell::new(Vec::new());
    let delete = std::cell::Cell::new(None);
    let result = property_table(tr("Usages"), columns).show_items(ui, &source, &mut |key, cx| {
        let index = keys.iter().position(|k| k == key).unwrap_or_default();
        let data = &rows[index];
        let edits = &edits;
        let delete = &delete;
        let item = ListRow::new(format!("{} ({})", data.name, data.components.as_deref().unwrap_or_default()))
            .cells(cx.cells())
            .cell_field(GRIP, Icon::new(crate::viewport_toolbar::grip_icon()), |_| {})
            .cell_field(MASK, Select::new(label("Components", index), Bind::given(data.components.clone().unwrap_or_default()), &masks), move |out| {
                if !out.events.is_empty() {
                    edits.borrow_mut().push((index, MASK, out.events));
                }
            });
        let usage_label = label(if value_port { "Usage" } else { "Component Usage" }, index);
        let item = if let Some(known) = ComponentUsage::ALL.iter().find(|v| v.id.eq_ignore_ascii_case(&data.name)) {
            item.cell_field(USAGE, Select::new(usage_label, Bind::given(known.id.to_owned()), &semantics), move |out| {
                if !out.events.is_empty() {
                    edits.borrow_mut().push((index, USAGE, out.events));
                }
            })
        } else {
            item.cell_field(USAGE, ComboBox::new(usage_label, Bind::given(data.name.clone()), &semantics), move |out| {
                if !out.edit.events.is_empty() {
                    edits.borrow_mut().push((index, USAGE, out.edit.events));
                }
            })
        };
        item.cell_field(SPACE, ComboBox::new(label("Color space", index), Bind::given(data.color_space.clone().unwrap_or_default()), &spaces), move |out| {
            if !out.edit.events.is_empty() {
                edits.borrow_mut().push((index, SPACE, out.edit.events));
            }
        })
        .cell_field(REMOVE, IconButton::new(IconSpec::svg(IconId::new("close"))).label(label("Remove usage", index)), move |out| {
            if out.clicked() {
                delete.set(Some(index));
            }
        })
    });

    drop(source);
    for (index, field, events) in edits.into_inner() {
        let rows = current(app, id);
        edit_row(app, id, "usages", &rows, index, &events, |row, v| {
            if field == USAGE {
                row.name.clone_from(v);
            } else {
                let value = if field == MASK { &mut row.components } else { &mut row.color_space };
                *value = (!v.is_empty()).then(|| v.clone());
            }
        });
    }
    let mut live = current(app, id);
    if reorder(&mut keys, &mut live, delete.get(), &result.events) {
        replace(app, id, &live);
    }
    app.controls_for(id).usage_keys = keys;

    craft_ui::layout_components::Row::new().fill_width().align(RowAlign::End).show(ui, |ui, _| {
        if Button::new(tr("Add item")).icon(IconSpec::svg(IconId::new("plus"))).show(ui).clicked() {
            let mut live = current(app, id);
            live.push(UsageBinding { name: ComponentUsage::ANY.id.into(), components: (!value_port).then(|| "RGBA".into()), color_space: None });
            replace(app, id, &live);
        }
    });
}

fn metadata_resources(package: &materialcraft_engine::core::Package, rows: &[materialcraft_engine::core::MetadataEntry]) -> Vec<Entry<(String, String)>> {
    use materialcraft_engine::core::MetadataKind;

    if !rows.iter().any(|row| row.kind == MetadataKind::Url) {
        return Vec::new();
    }

    let mut resources = vec![Entry::new((String::new(), String::new()), tr("None"))];
    resources.extend(package.resources.iter().map(|r| Entry::new((r.sbs_path(), String::new()), r.name.clone())));
    for (path, dependency) in &package.dependencies {
        resources.extend(dependency.resources.iter().map(|r| Entry::new((r.sbs_path(), path.clone()), format!("{} / {}", dependency.name, r.name))));
    }

    // Keep unresolved selections available until the user replaces them
    for r in rows.iter().filter(|r| r.kind == MetadataKind::Url && !r.value.is_empty()) {
        let key = (r.value.clone(), r.package.clone());
        if !resources.iter().any(|e| e.value() == Some(&key)) {
            resources.push(Entry::new(key, r.value.clone()));
        }
    }

    resources
}

fn metadata(app: &mut MaterialCraftApp, ui: &mut Ui, node: &Node) {
    use materialcraft_engine::core::MetadataKind;
    const KIND: ColumnKey = ColumnKey::new("type");
    const KEY: ColumnKey = ColumnKey::new("key");
    const VALUE: ColumnKey = ColumnKey::new("value");
    let rows = node.port_metadata.as_deref().map_or(&[][..], |m| m.entries.as_slice());
    let id = node.id;
    let mut keys = row_keys(&mut app.controls_for(id).metadata_keys, rows.len());
    let delete = std::cell::Cell::new(None);
    let edits = RefCell::new(Vec::new());
    let kinds = [Entry::new(MetadataKind::String, tr("String")), Entry::new(MetadataKind::Url, tr("Resource URL"))];
    let resources = metadata_resources(&app.session.pkg, rows);

    if !rows.is_empty() {
        let columns = vec![
            ColumnSpec::new(GRIP, "", ColumnWidth::Controls(1.2)),
            ColumnSpec::new(KIND, tr("Type"), ColumnWidth::fill(0.9)),
            ColumnSpec::new(KEY, tr("Key"), ColumnWidth::fill(1.0)),
            ColumnSpec::new(VALUE, tr("Value"), ColumnWidth::fill(1.3)),
            ColumnSpec::new(REMOVE, "", ColumnWidth::Controls(1.2)),
        ];
        let source = craft_behavior::keyed(&keys, |k| *k);
        let result = property_table(tr("Metadata entries"), columns).show_items(ui, &source, &mut |key, cx| {
            let i = keys.iter().position(|k| k == key).unwrap_or_default();
            let row = &rows[i];
            let edits = &edits;
            let delete = &delete;
            let item = ListRow::new(row.key.clone())
                .cells(cx.cells())
                .cell_field(GRIP, Icon::new(crate::viewport_toolbar::grip_icon()), |_| {})
                .cell_field(KIND, Select::new(label("Metadata type", i), Bind::given(row.kind), &kinds), move |out| {
                    if !out.events.is_empty() {
                        edits.borrow_mut().push((i, MetadataFieldEdit::Type(out.events)));
                    }
                })
                .cell_field(KEY, TextField::new(label("Metadata key", i), Bind::given(row.key.clone())), move |out| {
                    if !out.events.is_empty() {
                        edits.borrow_mut().push((i, MetadataFieldEdit::Key(out.events)));
                    }
                });
            let item = match row.kind {
                MetadataKind::String => item.cell_field(VALUE, TextField::new(label("Metadata value", i), Bind::given(row.value.clone())), move |out| {
                    if !out.events.is_empty() {
                        edits.borrow_mut().push((i, MetadataFieldEdit::Text(out.events)));
                    }
                }),
                MetadataKind::Url => item.cell_field(
                    VALUE,
                    Select::new(label("Metadata resource", i), Bind::given((row.value.clone(), row.package.clone())), &resources),
                    move |out| {
                        if !out.events.is_empty() {
                            edits.borrow_mut().push((i, MetadataFieldEdit::Resource(out.events)));
                        }
                    },
                ),
            };
            item.cell_field(REMOVE, IconButton::new(IconSpec::svg(IconId::new("close"))).label(label("Remove metadata", i)), move |out| {
                if out.clicked() {
                    delete.set(Some(i));
                }
            })
        });
        drop(source);
        for (i, field) in edits.into_inner() {
            match field {
                MetadataFieldEdit::Key(events) => edit_metadata(app, id, i, &events, |row, key| row.key.clone_from(key)),
                MetadataFieldEdit::Text(events) => edit_metadata(app, id, i, &events, |row, text| row.value.clone_from(text)),
                MetadataFieldEdit::Resource(events) => edit_metadata(app, id, i, &events, |row, (path, package)| {
                    row.value.clone_from(path);
                    row.package.clone_from(package);
                }),
                MetadataFieldEdit::Type(events) => edit_metadata(app, id, i, &events, |row, kind| {
                    if row.kind != *kind {
                        row.kind = *kind;
                        row.value.clear();
                        row.package.clear();
                    }
                }),
            }
        }
        let mut live = live_metadata(app, id);
        if reorder(&mut keys, &mut live, delete.get(), &result.events) {
            edit_commit::run_alone(app, COMMAND, json!({"id":id.0,"metadata":live}));
        }
    }
    app.controls_for(id).metadata_keys = keys;
}

fn add_metadata(app: &mut MaterialCraftApp, id: NodeId) {
    use materialcraft_engine::core::{MetadataEntry, MetadataKind};
    let mut entries = live_metadata(app, id);
    let key = (1..).map(|n| format!("metadata_{n}")).find(|k| entries.iter().all(|e| &e.key != k)).unwrap_or_default();
    entries.push(MetadataEntry { key, kind: MetadataKind::String, value: String::new(), package: String::new() });
    edit_commit::run_alone(app, COMMAND, json!({"id":id.0,"metadata":entries}));
}

fn live_metadata(app: &MaterialCraftApp, id: NodeId) -> Vec<materialcraft_engine::core::MetadataEntry> {
    app.session.graph().ok().and_then(|g| g.node(id).ok()).and_then(|n| n.port_metadata.as_deref()).map(|p| p.entries.clone()).unwrap_or_default()
}

fn edit_metadata<T>(
    app: &mut MaterialCraftApp,
    id: NodeId,
    index: usize,
    events: &EditEvents<T>,
    change: impl Fn(&mut materialcraft_engine::core::MetadataEntry, &T),
) {
    let rows = live_metadata(app, id);
    edit_row(app, id, "metadata", &rows, index, events, change);
}
