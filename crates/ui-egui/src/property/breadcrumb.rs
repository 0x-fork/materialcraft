use crate::{MaterialCraftApp, docking::Panel, i18n::tr};
use craft_ui::{contract::Show as _, display::Text};
use egui::Ui;
use materialcraft_engine::{
    FunctionGraphTarget, GraphTarget,
    core::{BaseParameter, Graph, Node, NodeId, PatternGraph, Value},
};

/// The node through which a breadcrumb's child graph was entered.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum OwnerProperties {
    Material(NodeId),
    Pattern { owner: NodeId, node: u32 },
    Function { target: FunctionGraphTarget, node: u32 },
}

pub(crate) struct BreadcrumbProperties {
    graph: GraphTarget,
    owner: Option<OwnerProperties>,
    context: u64,
}

pub(crate) fn pattern_graph(graph: &Graph, owner: NodeId) -> Option<&PatternGraph> {
    let node = graph.node(owner).ok()?;
    if node.def != "fx_map" {
        return None;
    }
    let value = node.params.get("pattern").or_else(|| materialcraft_engine::nodes::find("fx_map")?.param("pattern").map(|p| &p.default))?;
    if let Value::PatternGraph(graph) = value { Some(graph) } else { None }
}

impl OwnerProperties {
    pub(super) fn label(&self, graph: &Graph) -> Option<String> {
        match self {
            Self::Material(id) => graph.node(*id).ok().map(crate::graph::node_label),
            Self::Pattern { owner, node } => pattern_graph(graph, *owner)?.nodes.iter().find(|n| n.id == *node).map(|n| tr(n.kind.label()).to_owned()),
            Self::Function { target, node } => Some(materialcraft_engine::nodes::function::node_label(target.in_graph(graph).ok()?.node(*node)?).to_owned()),
        }
    }

    pub(super) fn show(&self, app: &mut MaterialCraftApp, ui: &mut Ui, graph: GraphTarget) {
        match self {
            Self::Material(id) => {
                let Some(node) = graph.get(&app.session).ok().and_then(|g| g.node(*id).ok()).cloned() else { return };
                super::inspect(app, ui, (graph, self), |app, ui| {
                    if graph == GraphTarget::active(&app.session) {
                        super::node::show(app, ui, &node);
                    } else {
                        background_material(app, ui, graph, &node);
                    }
                });
            }
            Self::Pattern { owner, node } => crate::pattern::properties::show_at(app, ui, graph, *owner, Some(*node)),
            Self::Function { target, node } => {
                crate::function::properties::show_at(app, ui, graph, target, *node);
            }
        }
    }
}

/// Active-canvas node commands require an active graph. Read the background owner's values from its own package.
fn background_material(app: &mut MaterialCraftApp, ui: &mut Ui, graph: GraphTarget, node: &Node) {
    let Ok(package) = graph.package(&app.session) else { return };
    Text::new(crate::graph::node_label(node)).show(ui);
    let definition = materialcraft_engine::nodes::find(&node.def);
    if let Some(definition) = definition {
        Text::new(tr(definition.description)).show(ui);
    }
    super::section(ui, "base", tr("Base parameters"), |ui| {
        for parameter in BaseParameter::ALL {
            display_value(ui, parameter.label(), &parameter.value(&node.base));
        }
    });
    if node.def == "graph_instance" {
        super::section(ui, "instance", tr("Instance parameters"), |ui| {
            if let Some((_, source)) = materialcraft_engine::eval::instance_graph(package, node) {
                Text::new(source.display_name().to_owned()).show(ui);
                for input in &source.exposed {
                    display_value(ui, &input.label, node.params.get(&input.id).unwrap_or(&input.default));
                }
            } else {
                Text::new(tr("The instanced graph is missing")).show(ui);
            }
        });
    } else if let Some(definition) = definition {
        super::section(ui, "specific", tr("Specific parameters"), |ui| {
            for parameter in &definition.params {
                display_value(ui, parameter.label, node.params.get(parameter.id).unwrap_or(&parameter.default));
            }
        });
    }
}

pub(crate) fn display_value(ui: &mut Ui, label: &str, value: &Value) {
    super::caption::caption(ui, tr(label), false);
    let value = match value {
        Value::Function(_) | Value::PatternGraph(_) | Value::Gradient(_) | Value::Curve(_) => tr(value.type_name()).to_owned(),
        _ => crate::graph::value_text::value_text(value),
    };
    Text::new(value).show(ui);
}

pub(crate) fn inspect_graph(app: &mut MaterialCraftApp, graph: GraphTarget) {
    inspect(app, graph, None);
}

pub(crate) fn inspect_owner(app: &mut MaterialCraftApp, graph: GraphTarget, owner: OwnerProperties) {
    inspect(app, graph, Some(owner));
}

fn inspect(app: &mut MaterialCraftApp, graph: GraphTarget, owner: Option<OwnerProperties>) {
    let Ok(root) = graph.get(&app.session) else { return };
    if owner.as_ref().is_some_and(|node| node.label(root).is_none()) {
        return;
    }
    crate::view3d::uninspect(app);
    app.inspected_folder = None;
    app.inspected_graph = Some(graph);
    app.breadcrumb_properties = Some(BreadcrumbProperties { graph, owner, context: super::panel_context(app) });
    app.ui.dock.focus(Panel::Properties);
}

pub(super) fn owner(app: &MaterialCraftApp) -> Option<&OwnerProperties> {
    let shown = app.breadcrumb_properties.as_ref()?;
    (app.inspected_graph == Some(shown.graph)).then_some(shown.owner.as_ref()).flatten()
}

pub(crate) fn clear_breadcrumb(app: &mut MaterialCraftApp) {
    if let Some(shown) = app.breadcrumb_properties.take()
        && app.inspected_graph == Some(shown.graph)
    {
        app.inspected_graph = None;
    }
}

pub(crate) fn clear_stale_breadcrumb(app: &mut MaterialCraftApp) {
    if let Some(shown) = &app.breadcrumb_properties
        && (shown.context != super::panel_context(app)
            || !shown.graph.get(&app.session).is_ok_and(|graph| shown.owner.as_ref().is_none_or(|owner| owner.label(graph).is_some())))
    {
        clear_breadcrumb(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::Role;
    use egui_kittest::{
        Harness,
        kittest::{By, Queryable as _},
    };
    use serde_json::json;

    #[test]
    fn inspecting_a_breadcrumb_owner_preserves_the_canvas_with_overlapping_node_ids() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        let id = NodeId(app.run("graph.node.add", json!({"def":"pixel_processor","label":"Parent processor"})).unwrap()["id"].as_u64().unwrap());
        let parent = GraphTarget::active(&app.session);
        app.run("graph.duplicate", json!({"graph":parent.graph})).unwrap();
        let child = GraphTarget::active(&app.session);
        assert_ne!(child, parent);
        app.run("graph.select", json!({"ids":[id]})).unwrap();
        app.run("graph.node.rename", json!({"id":id,"label":"Child processor"})).unwrap();
        inspect_owner(&mut app, parent, OwnerProperties::Material(id));
        let mut h = Harness::builder()
            .with_size(egui::vec2(440.0, 900.0))
            .with_context_setup(super::super::input::install_decimal_point_runtime)
            .build_ui_state(|ui, app| super::super::show(app, ui), app);
        h.run_steps(3);
        assert_eq!(GraphTarget::active(&h.state().session), child);
        assert_eq!(h.state().session.selection, [id]);
        assert_eq!(super::super::title(h.state()), "Parent processor - Properties");
        assert!(h.query(By::new().role(Role::Label).label("Parent processor")).is_some());
        assert!(h.query(By::new().role(Role::Label).label("Child processor")).is_none());
        inspect_graph(h.state_mut(), parent);
        h.run_steps(2);
        assert!(h.query_all(By::new().label("Identifier")).next().is_some());
        assert_eq!(GraphTarget::active(&h.state().session), child);
        h.state_mut().run("graph.select", json!({"ids":[id]})).unwrap();
        h.run_steps(2);
        assert_eq!(super::super::title(h.state()), "Child processor - Properties");
        assert_eq!(parent.get(&h.state().session).unwrap().node(id).unwrap().label, "Parent processor");
    }
}
