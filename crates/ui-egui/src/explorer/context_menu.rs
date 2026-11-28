use super::{ExplorerTarget, explorer_menu_state::ExplorerMenuState};
use crate::menus::{self, Row, shortcut_label};
use crate::i18n::tr;
use craft_ui::contract::{Props as _, Show as _, ShowContainer as _};
use craft_ui::display::Divider;
use craft_ui::menu::{Menu, MenuItem};

#[cfg(test)]
#[path = "context_menu.test.rs"]
mod tests;

/// Rows the browser can't offer: it has no folders to show or package files to open
fn hidden(command: &str) -> bool {
    cfg!(target_arch = "wasm32") && matches!(command, menus::EXPLORER_SHOW_IN_FOLDER | menus::EXPLORER_OPEN_DEPENDENCIES)
}

/// A row of a resource folder's own menu.
const fn folder_row(label: &'static str, id: &'static str, shortcut: &'static str) -> Row {
    Row { menu: "explorer.folder", sub: None, label, id, shortcut: Some(shortcut) }
}

/// The separator row.
const SEPARATOR: Row = Row { menu: "explorer.folder", sub: None, label: "-", id: "", shortcut: None };

/// The rows the menu of `target` lists, in order (a separator is the label `"-"`). `show` draws exactly these and
/// `offers` reads exactly these, so the two cannot drift.
fn listed(target: &ExplorerTarget) -> Vec<Row> {
    match target {
        ExplorerTarget::Package { .. } => menus::EXPLORER_PACKAGE.to_vec(),
        // Resource folders hold folders and resources, not graphs
        ExplorerTarget::Folder { .. } if target.is_resources() => {
            let mut rows: Vec<Row> = menus::EXPLORER_NEW.iter().filter(|row| row.id == "folder.create").copied().collect();
            rows.extend_from_slice(menus::EXPLORER_IMPORT);
            if !target.is_resources_root() {
                rows.extend([SEPARATOR, folder_row("Rename", "folder.rename", "F2"), folder_row("Remove", "folder.remove", "Delete")]);
            }
            rows
        }
        ExplorerTarget::Folder { .. } => {
            let mut rows = menus::EXPLORER_NEW.to_vec();
            rows.push(SEPARATOR);
            rows.extend_from_slice(menus::EXPLORER_FOLDER);
            rows
        }
        ExplorerTarget::Graph { .. } => menus::EXPLORER_GRAPH.to_vec(),
        ExplorerTarget::Resource { .. } => menus::EXPLORER_RESOURCE.to_vec(),
        ExplorerTarget::Node { .. } => Vec::new(),
    }
}

/// Draw one action row; an empty id is a row that is not available yet.
fn item(ui: &mut egui::Ui, row: &Row, state: &ExplorerMenuState, action: &mut Option<&'static str>) {
    // PLAN: q127 — the shortcut text and the enabled rule wait for the answer on command rows for these menus.
    let mut entry = MenuItem::new(tr(row.label)).enabled(state.enabled(row.id));
    if let Some(shortcut) = row.shortcut {
        entry = entry.shortcut(shortcut_label(ui.ctx(), shortcut));
    }
    if row.id.is_empty() {
        entry = entry.description(tr("Not available yet"));
    }
    if entry.show(ui).ran {
        *action = Some(row.id);
    }
}

/// Draw menu rows; consecutive rows that share a submenu draw as that submenu.
fn draw(ui: &mut egui::Ui, rows: &[Row], state: &ExplorerMenuState, action: &mut Option<&'static str>) {
    let mut at = 0;
    while at < rows.len() {
        let row = rows[at];
        let Some(label) = row.sub else {
            if row.label == "-" {
                Divider::horizontal().show(ui);
            } else if !hidden(row.id) {
                item(ui, &row, state, action);
            }
            at += 1;
            continue;
        };
        let end = rows[at..].iter().position(|entry| entry.sub != Some(label)).map_or(rows.len(), |len| at + len);
        let entries = &rows[at..end];
        at = end;
        let enabled = entries.iter().any(|entry| state.enabled(entry.id));
        let _ = Menu::submenu_row_enabled(ui, tr(label), enabled, |ui, _| {
            for entry in entries {
                item(ui, &Row { shortcut: None, ..*entry }, state, action);
            }
        });
    }
}

/// The name of the menu for the access tree: the kind of row it hangs from.
fn kind(target: &ExplorerTarget) -> &'static str {
    match target {
        ExplorerTarget::Package { .. } => "Package menu",
        ExplorerTarget::Folder { .. } => "Folder menu",
        ExplorerTarget::Graph { .. } => "Graph menu",
        ExplorerTarget::Node { .. } => "Node menu",
        ExplorerTarget::Resource { .. } => "Resource menu",
    }
}

/// Build the context menu for a package, folder, graph or resource, hung from the `List`'s response, and return the
/// command id a row ran this pass. A node has no menu.
pub(super) fn show(ui: &mut egui::Ui, opener: &egui::Response, target: &ExplorerTarget, state: &ExplorerMenuState) -> Option<&'static str> {
    let rows = listed(target);
    if rows.is_empty() {
        return None;
    }
    let mut action = None;
    let _ = Menu::context(tr(kind(target)), opener).show(ui, |ui, _| draw(ui, &rows, state, &mut action));
    action
}

/// True when the target's row menu lists the command and the platform does not hide it, built from the same rows as `show`.
pub(super) fn offers(target: &ExplorerTarget, command: &str) -> bool {
    !command.is_empty() && !hidden(command) && listed(target).iter().any(|row| row.id == command)
}
