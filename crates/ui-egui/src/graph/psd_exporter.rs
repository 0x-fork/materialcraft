//! Tools > Export layered PSD...: a panel that lists node images of the open graph as the layers of a PSD file, in
//! folders, and writes the file with `file.exportPsd`.

use craft_behavior::{IconId, SelectionChange, keyed};
use craft_ui::buttons::{Button, IconButton};
use craft_ui::contract::{Bind, CollectionEvent, PopupKind, Props as _, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Trigger, clicked};
use craft_ui::dialog::Dialog;
use craft_ui::display::{Shade, Spinner, Text};
use craft_ui::layout_components::Row;
use craft_ui::list::{List, ListRow};
use craft_ui::menu::{Menu, MenuItem};
use craft_ui::primitives::IconSpec;
use craft_ui::text::TextField;
use egui::Ui;
use materialcraft_engine::core::Node;
use serde_json::{Value, json};

use super::{psd_entry::PsdEntry, psd_export_action::PsdExportAction, psd_layer::PsdLayer};
use crate::MaterialCraftApp;
use crate::i18n::tr;
use crate::native_dialogs::GraphRef;

/// A row of the list: an entry, and the layer inside it when the entry is a folder.
type RowKey = (usize, Option<usize>);

/// The panel: the file to write, the list's entries, the selected row, and the package, graph and graph path whose
/// nodes the layers are (node ids are per graph, and a removed graph's index passes to the next one).
pub(crate) struct PsdExporter {
    file: String,
    entries: Vec<PsdEntry>,
    selected: Option<RowKey>,
    graph: GraphRef,
}

/// Opens the panel for the open graph; it keeps its layers while it stays on that graph.
pub(crate) fn open(app: &mut MaterialCraftApp) {
    let graph = GraphRef::active(app);
    if app.graph.psd_export.as_ref().is_none_or(|panel| panel.graph != graph) {
        app.graph.psd_export = Some(PsdExporter { file: String::new(), entries: Vec::new(), selected: None, graph });
    }
}

/// The file the "..." button's save dialog picked.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn picked_file(app: &mut MaterialCraftApp, path: String) {
    if let Some(panel) = &mut app.graph.psd_export {
        panel.file = path;
    }
}

/// Draws the panel while it is open on the open graph; another graph closes it.
pub(crate) fn show(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let Some(mut panel) = app.graph.psd_export.take() else { return };
    if panel.graph != GraphRef::active(app) {
        return;
    }

    let mut open = true;
    let mut action = None;

    // The panel's export, or another, runs on a worker: Export waits for it
    #[cfg(not(target_arch = "wasm32"))]
    let busy = app.material_export.busy();
    #[cfg(target_arch = "wasm32")]
    let busy = false;
    let _ = Dialog::new(tr("PSD EXPORTER")).id_salt("psd-export").modeless().resizable(true).opened(Bind::bound(&mut open)).show(ui, |ui, _| {
        action = body(ui, &mut panel, busy);
    });
    match action {
        Some(PsdExportAction::AddGroup) => {
            let name = format!("{} {}", tr("Group"), panel.entries.iter().filter(|entry| matches!(entry, PsdEntry::Group { .. })).count() + 1);
            panel.entries.insert(0, PsdEntry::Group { name, layers: Vec::new() });
            panel.selected = Some((0, None));
        }
        Some(PsdExportAction::AddSelection) => add_selection(app, &mut panel),
        Some(PsdExportAction::RemoveSelection) => remove_selected(&mut panel),
        Some(PsdExportAction::RemoveAll) => {
            panel.entries.clear();
            panel.selected = None;
        }
        Some(PsdExportAction::Browse) => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let name = app.session.graph().map(|graph| graph.name.clone()).unwrap_or_default();
                let request = craft_host::PickRequest::save("psd").title(tr("Export layered PSD")).file_name(format!("{name}.psd")).filter(tr("PSD"), &["psd"]);
                let target = GraphRef::active(app);
                crate::native_dialogs::ask(app, request, crate::native_dialogs::Then::PsdFile(target));
            }
        }
        Some(PsdExportAction::Export) => export(app, &panel),
        None => {}
    }

    if open {
        app.graph.psd_export = Some(panel);
    }
}

/// The file row, the layer tools, the layer list and the Export button.
fn body(ui: &mut Ui, panel: &mut PsdExporter, busy: bool) -> Option<PsdExportAction> {
    let mut action = None;
    Row::new().show(ui, |ui, _| {
        Text::new(tr("File:")).shade(Shade::Muted).show(ui);
        let _ = TextField::new(tr("File"), Bind::bound(&mut panel.file)).show(ui);
        if clicked(&Button::new("...").show(ui)) {
            action = Some(PsdExportAction::Browse);
        }
    });

    Row::new().show(ui, |ui, _| {
        Text::new(tr("Layers")).shade(Shade::Muted).show(ui);
        let group = tr("Add group");
        if IconButton::new(IconSpec::svg(IconId::new("folder"))).label(group).tooltip(group).show(ui).clicked() {
            action = Some(PsdExportAction::AddGroup);
        }

        let add = tr("Add layer");
        let button = IconButton::new(IconSpec::svg(IconId::new("plus"))).label(add).tooltip(add).popup(PopupKind::Menu).show(ui);
        Menu::new(add).opened_by(&button.response, Trigger::Press).show(ui, |ui, _| {
            // Which image a layer added alone takes is not known yet
            let _ = MenuItem::new(format!("{} ({})", tr("Add layer"), tr("Not available yet"))).enabled(false).show(ui);
            if MenuItem::new(tr("Add layers from graph selection")).show(ui).ran {
                action = Some(PsdExportAction::AddSelection);
            }
        });
        let remove = tr("Remove");
        let button = IconButton::new(IconSpec::svg(IconId::new("trash"))).label(remove).tooltip(remove).popup(PopupKind::Menu).show(ui);
        Menu::new(remove).opened_by(&button.response, Trigger::Press).show(ui, |ui, _| {
            if MenuItem::new(tr("Remove selection")).enabled(panel.selected.is_some()).show(ui).ran {
                action = Some(PsdExportAction::RemoveSelection);
            }

            if MenuItem::new(tr("Remove all layers")).enabled(!panel.entries.is_empty()).show(ui).ran {
                action = Some(PsdExportAction::RemoveAll);
            }
        });
    });

    let rows = rows(&panel.entries);
    let source = keyed(&rows, |row: &(RowKey, &str, bool)| row.0);
    let response = List::new(tr("Layers")).select(SelectMode::Single).natural_height(true).show_items(ui, &source, &mut |key, item| {
        let (_, name, group) = rows[item.at];
        let row = ListRow::new(name.to_owned()).depth(usize::from(key.1.is_some()));
        if group { row.icon(IconSpec::svg(IconId::new("folder"))) } else { row }
    });
    for event in response.events {
        if let CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } = event {
            panel.selected = keys.last().copied();
        }
    }

    let ready = !busy && !cfg!(target_arch = "wasm32") && !panel.file.trim().is_empty() && layer_count(&panel.entries) > 0;
    Row::new().show(ui, |ui, _| {
        if clicked(&Button::new(tr("Export")).enabled(ready).show(ui)) {
            action = Some(PsdExportAction::Export);
        }

        if busy {
            Spinner::new().show(ui);
            Text::new(tr("Exporting...")).shade(Shade::Muted).show(ui);
        }
    });
    action
}

/// The list's rows, top first: each entry, and under a folder its layers. Each row: its key, its name, and whether it
/// is a folder.
fn rows(entries: &[PsdEntry]) -> Vec<(RowKey, &str, bool)> {
    let mut rows = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        match entry {
            PsdEntry::Layer(layer) => rows.push(((at, None), layer.name.as_str(), false)),
            PsdEntry::Group { name, layers } => {
                rows.push(((at, None), name.as_str(), true));
                rows.extend(layers.iter().enumerate().map(|(inner, layer)| ((at, Some(inner)), layer.name.as_str(), false)));
            }
        }
    }
    rows
}

fn layer_count(entries: &[PsdEntry]) -> usize {
    entries
        .iter()
        .map(|entry| match entry {
            PsdEntry::Layer(_) => 1,
            PsdEntry::Group { layers, .. } => layers.len(),
        })
        .sum()
}

/// Adds the selected nodes as layers on top: into the selected folder (or the folder of the selected layer), else
/// at the top of the list.
fn add_selection(app: &MaterialCraftApp, panel: &mut PsdExporter) {
    let Ok(graph) = app.session.graph() else { return };
    let layers: Vec<PsdLayer> =
        app.session.selection.iter().filter_map(|id| graph.node(*id).ok()).map(|node| PsdLayer { node: node.id, name: layer_name(node) }).collect();
    match panel.selected.map(|(at, _)| at) {
        Some(at) if matches!(panel.entries.get(at), Some(PsdEntry::Group { .. })) => {
            if let Some(PsdEntry::Group { layers: inside, .. }) = panel.entries.get_mut(at) {
                let below = std::mem::replace(inside, layers);
                inside.extend(below);
            }
        }
        _ => {
            let below = std::mem::take(&mut panel.entries);
            panel.entries = layers.into_iter().map(PsdEntry::Layer).chain(below).collect();
            panel.selected = None;
        }
    }
}

/// A layer's name: the node's label, else the graph it instances, else its definition's name.
fn layer_name(node: &Node) -> String {
    if !node.label.is_empty() {
        return node.label.clone();
    }

    if let Some(instance) = &node.instance {
        return if instance.label.is_empty() { instance.graph.clone() } else { instance.label.clone() };
    }

    materialcraft_engine::nodes::find(&node.def).map_or_else(|| node.def.clone(), |definition| tr(definition.label).to_string())
}

fn remove_selected(panel: &mut PsdExporter) {
    match panel.selected.take() {
        Some((at, Some(inner))) => {
            if let Some(PsdEntry::Group { layers, .. }) = panel.entries.get_mut(at)
                && inner < layers.len()
            {
                layers.remove(inner);
            }
        }
        Some((at, None)) if at < panel.entries.len() => {
            panel.entries.remove(at);
        }
        _ => {}
    }
}

/// Writes the file with `file.exportPsd` off the UI thread: the layers' nodes are computed at full size on a copy of
/// the session, and the finished export reports in a toast and the Console.
fn export(app: &mut MaterialCraftApp, panel: &PsdExporter) {
    // As the Export window: the file may lie outside the folders an agent may write to
    if app.agent_driven() {
        app.toast(tr("An AI agent can't export from this window: it writes outside the agent folders"), true);
        return;
    }

    let layer = |layer: &PsdLayer| json!({"node": layer.node.0, "name": layer.name});
    let layers: Vec<Value> = panel
        .entries
        .iter()
        .map(|entry| match entry {
            PsdEntry::Layer(item) => layer(item),
            PsdEntry::Group { name, layers } => json!({"group": name, "layers": layers.iter().map(layer).collect::<Vec<_>>()}),
        })
        .collect();
    #[cfg(not(target_arch = "wasm32"))]
    if crate::export::export_psd(app, json!({"path": panel.file.trim(), "layers": layers})) {
        app.toast(tr("Exporting the layered PSD"), false);
    }
    #[cfg(target_arch = "wasm32")]
    let _ = layers;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_package_cannot_inherit_layers_or_the_destination() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        let id = app.session.graph_mut().unwrap().add_node("blur", [0.0; 2]);
        app.session.selection.push(id);
        open(&mut app);
        let mut panel = app.graph.psd_export.take().unwrap();
        add_selection(&app, &mut panel);
        assert_eq!(layer_count(&panel.entries), 1);
        panel.file = "original.psd".into();
        app.graph.psd_export = Some(panel);

        let mut replacement = materialcraft_engine::new_session();
        assert_eq!(replacement.graph_mut().unwrap().add_node("uniform", [0.0; 2]), id);
        materialcraft_engine::file_cmds::replace_package(&mut app.session, replacement.pkg, None);
        open(&mut app);

        let panel = app.graph.psd_export.unwrap();
        assert!(panel.entries.is_empty());
        assert!(panel.file.is_empty());
    }
}
