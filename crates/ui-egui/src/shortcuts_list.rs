//! Help ▸ Shortcuts. Keep edits in the dialog until OK, just as Preferences stages them.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use craft_keymap::{CommandDef, Keymap};
use craft_menu::shortcuts::{DialogState, FixedRow, Options, Outcome, ShortcutsDialog};
use egui::Ui;

use crate::MaterialCraftApp;
use crate::i18n::tr;

pub(crate) struct Editor {
    state: DialogState,
    map: Keymap,
    options: Options,
}

/// The shortcut editors inspect every command, including the engine catalog, on each draw.
pub(crate) fn action_menu(id: &str) -> Option<&'static str> {
    static MENUS: OnceLock<BTreeMap<&str, &str>> = OnceLock::new();
    MENUS.get_or_init(|| crate::menus::CATALOG.iter().filter(|row| row.label != "-").map(|row| (row.id, row.menu)).collect()).get(id).copied()
}

/// Offer keyboard actions and callable menu items. A bare engine id may need parameters.
/// The framework owns Quit, including in a text field.
pub(crate) fn application_action(def: &CommandDef) -> bool {
    let id = def.command.id.as_str();
    if id == "ui.graph.nodeSearch" && def.command.params.get("via").is_some() {
        // Graph preferences own the optional Tab behavior.
        return false;
    }
    !def.defaults.is_empty()
        || id.starts_with("view2d.channel.")
        || id.starts_with("view3d.tool.")
        || matches!(id, "window.quit" | "edit.pasteWithoutLinks" | "edit.selectNone" | "graph.selectUpstream" | "graph.selectDownstream")
        || id == "graph.align" && def.command.params.get("mode").is_some()
        || (!id.starts_with(crate::node_shortcuts::NODE_ADD) && !matches!(id, "ui.quit" | "ui.view.graph") && action_menu(id).is_some())
}

/// Shared reference rows, translated by the view that presents them.
pub(crate) fn fixed(mac: bool) -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    [
        ("Navigation", "Zoom the graph and the views", "Wheel"),
        ("Navigation", "Zoom at the pointer", if mac { "Option + right drag" } else { "Alt + right drag" }),
        ("Navigation", "Zoom faster", if mac { "Shift + Wheel / Shift + Option + right drag" } else { "Shift + Wheel / Shift + Alt + right drag" }),
        ("Navigation", "Pan", if mac { "Middle drag / Command + right drag" } else { "Middle drag / Ctrl + right drag" }),
        ("Graph", "Pan on a trackpad", "Two-finger scroll"),
        ("Graph", "Zoom on a trackpad", "Pinch"),
        ("Graph", "Toggle a node or extend a box selection", if mac { "Command + click or drag" } else { "Ctrl + click or drag" }),
        ("Graph", "Subtract from a box selection", "Shift + drag"),
        ("Graph", "Move without snapping", if mac { "Command + drag" } else { "Ctrl + drag" }),
        ("Graph", "Move just the frame", if mac { "Option + drag" } else { "Alt + drag" }),
        ("Graph", "Move a link from an input", "Shift + drag"),
        ("Graph", "Branch a link from an input", if mac { "Command + drag" } else { "Ctrl + drag" }),
        ("Graph", "Disconnect a port", if mac { "Option + click" } else { "Alt + click" }),
        ("Graph", "Insert a dot on a link", if mac { "Option + click" } else { "Alt + click" }),
        ("Graph", "Preview a node in 2D", if mac { "Option + click" } else { "Alt + click" }),
        ("3D View", "Orbit the camera", "Left drag"),
        ("3D View", "Turn the environment", "Control + Shift + right drag"),
        ("3D View", "Orbit the first light", "Shift + left drag"),
        ("3D View", "Move the active light closer or farther", "Shift + right drag"),
        ("3D View", "Select mesh", "Shift + click"),
        ("Explorer", "Open a graph", "Enter"),
        ("Explorer", "Rename a graph or folder", "F2"),
        ("Explorer", "Remove a graph or folder", "Delete"),
        ("Unavailable", "Publish an SBSAR package", if mac { "Command + P" } else { "Ctrl + P" }),
        ("Unavailable", "Switch compute engine", "F9"),
        ("Unavailable", "Dock a node", "D"),
        ("Unavailable", "Switch to single connections (always active)", "1"),
        ("Unavailable", "Grouped material links", "2"),
        ("Unavailable", "Compact material links", "3"),
        ("Unavailable", "Drag a node into a viewer", "Right drag"),
        ("Unavailable", "Select through frame borders", if mac { "Option + drag" } else { "Alt + drag" }),
    ]
    .into_iter()
}

impl Editor {
    fn new(map: Keymap) -> Self {
        let mac = map.platform().is_mac();
        let mut options = Options::default();
        options.title = Some(tr("Shortcuts").to_owned());
        options.allow_keep = false;
        options.summary = false;
        options.backspace_clears = true;
        options.visible = Some(|def| application_action(def) || def.command.id.starts_with(crate::node_shortcuts::NODE_ADD));
        options.fixed = fixed(mac).map(|(group, label, keys)| FixedRow::new(tr(group), tr(label), tr(keys))).collect();
        Self { state: DialogState::new(), map, options }
    }
}

pub(crate) fn show(app: &mut MaterialCraftApp, ui: &mut Ui) {
    if app.shortcuts.is_none() {
        let Some(map) = craft_ui::runtime::commands::keymap(ui.ctx()) else {
            app.ui.windows.shortcuts = false;
            return;
        };
        app.shortcuts = Some(Editor::new((*map).clone()));
    }
    let Some(editor) = app.shortcuts.as_mut() else { return };
    let out = ShortcutsDialog::new(&mut editor.map).options(&editor.options).show(ui, &mut editor.state);
    if matches!(out.outcome, Some(Outcome::Ok)) {
        app.ui.shortcut_overrides = editor.map.overrides().clone();
        app.apply_prefs();
    }
    if app.shortcuts.as_ref().is_some_and(|editor| !editor.state.is_open()) {
        app.shortcuts = None;
        app.ui.windows.shortcuts = false;
    }
}
