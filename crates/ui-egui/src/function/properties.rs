use crate::{MaterialCraftApp, graph::node_selection, i18n::tr};
use craft_ui::contract::{Props as _, Show as _};
use egui::Ui;
use materialcraft_engine::{
    core::{FunctionGraph, Value},
    nodes::function::node_label,
};

fn current(app: &MaterialCraftApp) -> Option<(&FunctionGraph, u32)> {
    let editor = app.function_editor.as_ref()?;
    let graph = editor.current(app)?;
    let id = node_selection::inspected(&editor.selection, editor.inspected_node)?;
    graph.node(id)?;
    Some((graph, id))
}

pub(crate) fn title(app: &MaterialCraftApp) -> Option<String> {
    let (graph, id) = current(app)?;
    let label = node_label(graph.node(id)?);
    Some(format!("{label} - {}", tr("Properties")))
}

pub(crate) fn show(app: &mut MaterialCraftApp, ui: &mut Ui) -> bool {
    let Some((graph, id)) = current(app) else { return false };
    let Some(node) = graph.node(id) else { return false };
    let op = node.op.clone();
    let value = node.value.clone();
    let instance = node.instance.clone();
    let source = node.source.clone();
    let missing = node.missing.is_some();
    let output = materialcraft_engine::nodes::function::output_node(graph).is_some_and(|n| n.id == id);
    let target = app.function_editor.as_ref().and_then(|e| e.command_target());
    let Some(target) = target else { return false };
    // The material panel's container, so every graph type's Properties keep one inset; the dock tab names the node.
    let salt = (app.session.graph, "function-node", id);
    crate::properties::inspect(app, ui, salt, |app, ui| {
        if output {
            let _ = craft_ui::display::Text::new(tr("Output node")).show(ui);
        }
        if let Some(instance) = &instance {
            let package = if instance.package.is_empty() { tr("This package") } else { tr(&instance.package) };
            let _ = craft_ui::display::Text::new(format!("{}: {package}", tr("Source"))).show(ui);
            let _ = craft_ui::display::Text::new(tr(&instance.graph).to_owned()).show(ui);
            if let Some(Err(error)) = &source {
                let _ = craft_ui::display::Text::new(error.clone()).tone(craft_theme::variant::Tone::Bad).show(ui);
            }
        }
        if missing {
            let _ = craft_ui::display::Text::new(tr("Missing function operation")).tone(craft_theme::variant::Tone::Bad).show(ui);
            return;
        }
        let Some(value) = &value else { return };
        let getter = (op.starts_with("get_") || op == "isdefined") && matches!(value, Value::Text(_));
        // A standalone function can run inside a processor, so its samplers keep their addressing choice
        let scope = match (&target, target.scope(&app.session)) {
            (materialcraft_engine::FunctionGraphTarget::Graph, materialcraft_engine::nodes::function::FunctionScope::Node) => {
                materialcraft_engine::nodes::function::FunctionScope::PixelProcessor
            }
            (_, scope) => scope,
        };
        let events = if let Some(events) = super::node_setting::show(ui, &op, value, scope) {
            events
        } else if getter && let Value::Text(name) = value {
            crate::properties::caption::caption(ui, tr("Variable name"), false);
            let entries: Vec<_> = target
                .variables(&app.session, id)
                .ok()
                .unwrap_or_default()
                .into_iter()
                .map(|v| craft_ui::contract::Entry::new(v.name.clone(), v.name))
                .collect();
            let mut shown = name.clone();
            let output = craft_ui::pickers::ComboBox::new(tr("Variable name"), craft_ui::contract::Bind::bound(&mut shown), &entries)
                .placeholder(tr("Variable name"))
                .sizing(craft_ui::contract::Sizing::FillWidth)
                .show(ui);
            output.edit.events.map(Value::Text)
        } else {
            if !matches!(value, Value::Bool(_)) {
                crate::properties::caption::caption(ui, tr("Value"), false);
            }
            crate::value_editor::show(ui, value)
        };
        let _ = crate::edit_commit::send(
            app,
            &events,
            "graph.function.edit",
            |value| serde_json::json!({"target":target, "edit":{"action":"value", "id":id, "value":value}, "merge":true}),
        );
    });
    true
}

#[cfg(test)]
mod tests {
    use crate::function::{FunctionEditor, FunctionTarget};
    use crate::{MaterialCraftApp, UiState};
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{By, NodeT as _, Queryable};
    use materialcraft_engine::core::{FunctionGraph, NodeId, Value};
    use serde_json::json;

    /// Guards the function node panel (review on #347): a constant's value has its caption above it, and a vector's
    /// components carry their letters and share one line inside the panel.
    #[test]
    fn a_vector_constant_shows_its_caption_and_its_named_components_on_one_line() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        app.run("file.new", json!({"kind": "function"})).unwrap();
        let mut graph = FunctionGraph::default();
        let id = graph.add_constant(Value::Int3([1, 2, 3]));
        app.run("graph.function.set", json!({"function": graph})).unwrap();
        let mut editor = crate::function::FunctionEditor::standalone(app.session.graph);
        editor.selection = vec![id];
        app.function_editor = Some(editor);
        let harness = inspect_selection(app);

        let caption = harness.get_all(By::new().label("Value")).find(|node| node.accesskit_node().role() == Role::Label).expect("a Value caption").rect();
        let components: Vec<_> =
            ["X", "Y", "Z"].iter().map(|axis| harness.get_all(By::new().role(Role::SpinButton).label(axis)).next().expect("component").rect()).collect();
        assert!(components.iter().all(|rect| caption.bottom() <= rect.top() + 0.5), "the caption {caption:?} sits above {components:?}");
        assert!(components.iter().all(|rect| (rect.top() - components[0].top()).abs() < 2.0), "one line: {components:?}");
        assert!(components.iter().all(|rect| rect.right() <= 320.0), "inside the panel: {components:?}");
    }

    fn inspect_selection(app: MaterialCraftApp) -> Harness<'static, MaterialCraftApp> {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(320.0, 600.0))
            .with_context_setup(|ctx| {
                MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
            })
            .build_ui_state(
                |ui, app: &mut MaterialCraftApp| {
                    super::show(app, ui);
                },
                app,
            );
        harness.run();

        harness
    }

    fn standalone(op: &str, value: Value) -> Harness<'static, MaterialCraftApp> {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        app.run("file.new", json!({"kind": "function"})).unwrap();
        let mut graph = FunctionGraph::default();
        let id = graph.add(op, &[], Some(value));
        app.run("graph.function.set", json!({"function": graph})).unwrap();
        let mut editor = FunctionEditor::standalone(app.session.graph);
        editor.selection = vec![id];
        app.function_editor = Some(editor);

        inspect_selection(app)
    }

    /// Guards the labelled controls of the encoded-setting nodes: the panel names a swizzle's components, a sampler's
    /// filtering and addressing and a loop's limit instead of showing the raw numbers.
    #[test]
    fn encoded_settings_show_their_names() {
        let cases: [(&str, Value, &[&str]); 3] = [
            ("iswizzle2", Value::Int2([0, 1]), &["X", "Y"]),
            ("samplecol", Value::Int2([0, 0]), &["Image input", "Filtering", "Addressing"]),
            ("while", Value::Int(32), &["Maximum iterations"]),
        ];
        for (op, value, names) in cases {
            let harness = standalone(op, value);
            for name in names {
                assert!(harness.get_all(By::new().label(name)).next().is_some(), "{op} shows {name}");
            }
        }
    }

    #[test]
    fn unsupported_setting_shapes_keep_the_caption_and_number_field() {
        for (op, value) in [("swizzle2", Value::Float(1.0)), ("samplecol", Value::Int(0))] {
            let harness = standalone(op, value);

            for role in [Role::Label, Role::SpinButton] {
                assert!(harness.query_all(By::new().role(role).label("Value")).next().is_some(), "{op} shows {role:?}");
            }
        }
    }

    #[test]
    fn a_parameter_sampler_inherits_addressing_from_its_node() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        let owner = NodeId(app.run("graph.node.add", json!({"def": "blur"})).unwrap()["id"].as_u64().unwrap());
        let mut graph = FunctionGraph::default();
        let id = graph.add("samplelum", &[], Some(Value::Int2([0, 0])));
        app.session.graph_mut().unwrap().node_mut(owner).unwrap().functions.insert("intensity".into(), graph);
        let mut editor = FunctionEditor::new(app.session.graph, owner, FunctionTarget::Dynamic("intensity".into()));
        editor.selection = vec![id];
        app.function_editor = Some(editor);

        let harness = inspect_selection(app);

        assert!(harness.query_all(By::new().label("Filtering")).next().is_some());
        assert!(harness.query_all(By::new().label("Addressing")).next().is_none());
    }
}
