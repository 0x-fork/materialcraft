use crate::properties::caption::{caption, saved_node};
use crate::{MaterialCraftApp, function::FunctionTarget, i18n::tr};
use craft_behavior::IconId;
use craft_ui::buttons::IconButton;
use craft_ui::contract::{Props as _, Show as _};
use craft_ui::primitives::IconSpec;
use egui::Ui;
use materialcraft_engine::core::{FunctionGraph, NodeId, Value};
use std::collections::BTreeMap;

/// The parameters pattern node `id` of the FX-Map node `owner` had as the package was last saved or opened.
fn saved_parameters(app: &MaterialCraftApp, owner: NodeId, id: u32) -> Option<BTreeMap<String, Value>> {
    let Some(Value::PatternGraph(graph)) = saved_node(app, owner)?.params.get("pattern") else { return None };
    graph.nodes.iter().find(|node| node.id == id).map(|node| node.parameters.clone())
}

pub(crate) fn title(app: &MaterialCraftApp) -> String {
    let kind = app.pattern_editor.as_ref().and_then(|editor| {
        let graph = editor.current(app)?;
        let inspected = crate::graph::node_selection::inspected(&editor.selection, editor.inspected_node);
        graph.nodes.iter().find(|node| Some(node.id) == inspected).map(|node| node.kind)
    });
    format!("{} - {}", kind.map_or("FX-Map", |kind| kind.label()), tr("Properties"))
}

pub(crate) fn show(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let Some(editor) = app.pattern_editor.as_ref() else { return };
    let inspected = crate::graph::node_selection::inspected(&editor.selection, editor.inspected_node);
    show_at(app, ui, materialcraft_engine::GraphTarget::active(&app.session), editor.node, inspected);
}

pub(crate) fn show_at(app: &mut MaterialCraftApp, ui: &mut Ui, target: materialcraft_engine::GraphTarget, owner: NodeId, inspected: Option<u32>) {
    let Some(graph) = target.get(&app.session).ok().and_then(|graph| crate::properties::pattern_graph(graph, owner)) else { return };
    let node_data = graph.nodes.iter().find(|node| Some(node.id) == inspected).cloned();
    let root = graph.root;
    let mut edits = Vec::new();
    let mut function_target = None;
    let active = target == materialcraft_engine::GraphTarget::active(&app.session);
    let saved = node_data.as_ref().filter(|_| active).and_then(|node| saved_parameters(app, owner, node.id));

    // Match the material panel inset and row layout
    let salt = (target, owner, node_data.as_ref().map(|node| node.id));
    crate::properties::inspect(app, ui, salt, |app, ui| {
        let Some(node) = &node_data else {
            let _ = craft_ui::display::Text::new(tr("Select a node to edit its parameters")).show(ui);
            return;
        };

        if root == Some(node.id) {
            let _ = craft_ui::display::Text::new(tr("Root node")).show(ui);
        }

        let Some(definition) = materialcraft_engine::nodes::pattern::definition(node.kind) else { return };
        for parameter in &definition.params {
            let value = node.parameters.get(parameter.id).unwrap_or(&parameter.default);
            if !active {
                crate::properties::display_value(ui, parameter.label, value);
                continue;
            }

            let unsaved = saved.as_ref().is_some_and(|saved| saved.get(parameter.id).unwrap_or(&parameter.default) != value);
            let function = matches!(value, Value::Function(_));
            let (mut to_function, mut open, mut reset) = (false, false, false);

            // Keep function and reset actions on the parameter caption line
            let mut actions = |ui: &mut Ui| {
                if function {
                    open |= IconButton::new(IconSpec::svg(IconId::new("fx"))).label(tr("Edit function")).show(ui).clicked();
                    reset |= IconButton::new(IconSpec::svg(IconId::new("undo"))).label(tr("Reset")).show(ui).clicked();
                } else {
                    to_function |= IconButton::new(IconSpec::svg(IconId::new("fx"))).label(tr("Function")).show(ui).clicked();
                }
            };

            ui.push_id(parameter.id, |ui| {
                if function {
                    crate::properties::caption::line(ui, |ui| caption(ui, tr(parameter.label), unsaved), &mut actions);
                    let _ = craft_ui::display::Text::new(tr("Function")).tone(craft_theme::variant::Tone::Accent).show(ui);
                } else {
                    super::parameter_value::show(app, ui, owner, node.id, parameter, value, unsaved, &mut actions);
                }
            });
            let target = || FunctionTarget::Pattern { node: node.id, parameter: parameter.id.to_string() };
            if open {
                function_target = Some(target());
            }

            if reset {
                edits.push((materialcraft_engine::PatternEdit::Value { id: node.id, parameter: parameter.id.into(), value: None }, false));
            }

            if to_function {
                edits.push((
                    materialcraft_engine::PatternEdit::Value {
                        id: node.id,
                        parameter: parameter.id.into(),
                        value: Some(Value::Function(Box::new(FunctionGraph::constant(value.clone())))),
                    },
                    false,
                ));
                function_target = Some(target());
            }
        }
    });
    for (edit, merge) in edits {
        app.run("graph.pattern.edit", serde_json::json!({"id": owner, "edit": edit, "merge": merge}));
    }

    if let Some(target) = function_target {
        crate::graph::subgraph_navigation::open_function(app, owner, target);
    }
}

#[cfg(test)]
mod tests {
    use crate::{MaterialCraftApp, UiState};
    use materialcraft_engine::core::{NodeId, PatternGraph, PatternNodeKind};
    use serde_json::json;

    /// An agent's `graph.select` aimed at the open FX-Map graph selects in its editor, so Properties and `ui.inspect` show
    /// it as they show a click (#449).
    #[test]
    fn an_automation_selection_reaches_the_open_fx_map_editor() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        let owner = NodeId(app.run("graph.node.add", json!({"def": "fx_map"})).unwrap()["id"].as_u64().unwrap());
        let graph = PatternGraph::with_root(PatternNodeKind::Quadrant);
        let root = graph.nodes[0].id;
        app.run("graph.pattern.set", json!({"id": owner.0, "pattern": graph})).unwrap();
        app.pattern_editor = Some(crate::pattern::PatternEditor::new(app.session.graph, owner));
        assert!(app.pattern_editor.as_ref().is_some_and(|editor| editor.selection.is_empty()));

        app.run("graph.comment.add", json!({"pattern": owner.0})).unwrap();
        assert!(app.session.annotation_selection.is_some());
        app.run("graph.select", json!({"ids": [root], "pattern": owner.0})).unwrap();
        assert_eq!(app.pattern_editor.as_ref().map(|editor| editor.selection.clone()), Some(vec![root]));
        assert!(app.session.annotation_selection.is_none(), "a selected node replaces the selected annotation");

        app.run("edit.selectNone", json!({"pattern": owner.0})).unwrap();
        assert!(app.pattern_editor.as_ref().is_some_and(|editor| editor.selection.is_empty()));
    }
}
