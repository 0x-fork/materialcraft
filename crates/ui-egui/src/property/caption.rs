//! A parameter's caption above its control, and whether its value has unsaved changes.

use crate::MaterialCraftApp;
use craft_ui::contract::Show as _;
use craft_ui::display::Text;
use egui::Ui;
use materialcraft_engine::core::{Node, NodeId};

/// `label` as a caption over its control: italic with a trailing " *" while the value has unsaved changes.
pub(crate) fn caption(ui: &mut Ui, label: &str, unsaved: bool) {
    let text = if unsaved { Text::new(marked(label, true)).italic() } else { Text::new(label.to_owned()) };
    let _ = text.show(ui);
}

/// `title` with the unsaved mark: " *" at its end while `unsaved`.
pub(crate) fn marked(title: &str, unsaved: bool) -> String {
    if unsaved { format!("{title} *") } else { title.to_owned() }
}

/// Node `id` of the open graph as the package was last saved or opened; `None` for a node or graph added since, or
/// once the undo history no longer holds that state.
pub(crate) fn saved_node(app: &MaterialCraftApp, id: NodeId) -> Option<&Node> {
    let graph = app.session.graph().ok()?;
    let saved = app.session.saved_package()?.graphs.get(app.session.graph).filter(|saved| saved.name == graph.name)?;
    saved.node(id).ok()
}
