//! Ordered channel assignments on a graph output.
use super::{caption, parameter::Actions};
use crate::{MaterialCraftApp, edit_commit, i18n::tr};
use craft_behavior::value::EditEvents;
use craft_ui::buttons::Button;
use craft_ui::contract::{Bind, Entry, Props as _, Show as _, Sizing};
use craft_ui::pickers::{ComboBox, Select};
use craft_ui::text::TextField;
use egui::Ui;
use materialcraft_engine::core::{ComponentUsage, NodeId, UsageBinding};
use serde_json::json;

const COMMAND: &str = "graph.node.output_settings";

/// Read the latest rows so a button click also sees a number or text edit committed on focus loss.
fn current(app: &MaterialCraftApp, id: NodeId) -> Vec<UsageBinding> {
    app.session.graph().ok().and_then(|graph| graph.node(id).ok()).map(|n| n.usage_bindings(ComponentUsage::index("baseColor"))).unwrap_or_default()
}

fn edit_row<T>(app: &mut MaterialCraftApp, id: NodeId, index: usize, events: &EditEvents<T>, change: impl Fn(&mut UsageBinding, &T)) {
    if events.is_empty() {
        return;
    }
    let rows = current(app, id);
    let _ = edit_commit::send(app, events, COMMAND, |v| {
        let mut rows = rows.clone();
        if let Some(row) = rows.get_mut(index) {
            change(row, v);
        }
        json!({"id":id.0, "usages":rows})
    });
}

fn replace(app: &mut MaterialCraftApp, id: NodeId, rows: &[UsageBinding]) {
    app.session.finish_edit();
    app.run(COMMAND, json!({"id":id.0,"usages":rows}));
    app.session.finish_edit();
}

fn label(text: &str, index: usize) -> String {
    if index == 0 { tr(text).into() } else { format!("{} {}", tr(text), index + 1) }
}

pub(super) fn usages(app: &mut MaterialCraftApp, ui: &mut Ui, id: NodeId, rows: &[UsageBinding], changed: bool, actions: Actions<'_>) {
    caption::line(ui, |ui| caption::caption(ui, tr("Component Usage"), changed), actions);
    let spaces = ["", "sRGB", "Linear", "Passthru", "SNorm", "DirectX normal", "OpenGL normal", "linear", "raw"];
    let mut color_spaces: Vec<_> = spaces.iter().map(|&space| Entry::new(space.to_owned(), space)).collect();
    for space in rows.iter().filter_map(|r| r.color_space.as_ref()) {
        if !color_spaces.iter().any(|entry| entry.value() == Some(space)) {
            color_spaces.push(Entry::new(space.clone(), space.clone()));
        }
    }
    for (index, row) in rows.iter().enumerate() {
        let structural_edit = ui
            .push_id((id, "output usage", index), |ui| {
                let name = label("Component Usage", index);
                if index > 0 {
                    caption::caption(ui, &name, false);
                }
                let mut choices: Vec<_> = ComponentUsage::ALL.iter().map(|usage| Entry::new(Some(usage.id), tr(usage.label))).collect();
                choices.push(Entry::new(None, tr("Custom")));
                let selected = ComponentUsage::ALL.iter().find(|u| u.id.eq_ignore_ascii_case(&row.name)).map(|u| u.id);
                let events = Select::new(name, Bind::given(selected), &choices).sizing(Sizing::FillWidth).show(ui).events;
                edit_row(app, id, index, &events, |row, name| row.name = name.unwrap_or("custom").into());
                if selected.is_none() {
                    let text = label("Usage name", index);
                    caption::caption(ui, &text, false);
                    let events = TextField::new(text, Bind::given(row.name.clone())).sizing(Sizing::FillWidth).show(ui).events;
                    edit_row(app, id, index, &events, |row, value| row.name.clone_from(value));
                }

                let name = label("Components", index);
                caption::caption(ui, &name, false);
                let components = ["RGBA", "RGB", "RG", "R", "G", "B", "A"];
                let mut choices = vec![Entry::new(None, tr("Unspecified"))];
                choices.extend(components.iter().map(|&mask| Entry::new(Some(mask.to_owned()), mask)));
                let selected = row.components.as_deref();
                if let Some(mask) = selected.filter(|mask| !components.contains(mask)) {
                    choices.push(Entry::new(Some(mask.to_owned()), mask.to_owned()));
                }
                let events = Select::new(name, Bind::given(row.components.clone()), &choices).sizing(Sizing::FillWidth).show(ui).events;
                edit_row(app, id, index, &events, |row, mask| row.components.clone_from(mask));

                let name = label("Color space", index);
                caption::caption(ui, &name, false);
                let mut space = row.color_space.clone().unwrap_or_default();
                let events = ComboBox::new(name, Bind::bound(&mut space), &color_spaces).sizing(Sizing::FillWidth).show(ui).edit.events;
                edit_row(app, id, index, &events, |row, value| row.color_space = (!value.is_empty()).then(|| value.clone()));

                ui.horizontal_wrapped(|ui| {
                    let mut updated = None;
                    if rows.len() > 1 {
                        for (name, dest) in [("Move up", index.checked_sub(1)), ("Move down", (index + 1 < rows.len()).then_some(index + 1))] {
                            if Button::new(label(name, index)).enabled(dest.is_some()).show(ui).clicked()
                                && let Some(dest) = dest
                            {
                                let mut rows = current(app, id);
                                if index < rows.len() && dest < rows.len() {
                                    rows.swap(index, dest);
                                    updated = Some(rows);
                                }
                            }
                        }
                    }
                    if Button::new(label("Remove usage", index)).show(ui).clicked() {
                        let mut rows = current(app, id);
                        if index < rows.len() {
                            rows.remove(index);
                            updated = Some(rows);
                        }
                    }
                    updated
                })
                .inner
            })
            .inner;
        if let Some(rows) = structural_edit {
            replace(app, id, &rows);
            return;
        }
    }
    if Button::new(tr("Add usage")).show(ui).clicked() {
        let mut rows = current(app, id);
        rows.push(UsageBinding { name: ComponentUsage::ANY.id.into(), components: Some("RGBA".into()), color_space: None });
        replace(app, id, &rows);
    }
}
