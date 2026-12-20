use crate::{MaterialCraftApp, i18n::tr};
use craft_ui::{contract::Show as _, display::Text};
use egui::Ui;
use materialcraft_engine::{
    FunctionGraphTarget, GraphTarget,
    core::{BaseParameter, Graph, Node, NodeId, Value},
};

/// The node through which a breadcrumb's child graph was entered.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum OwnerProperties {
    Material(NodeId),
    Pattern { owner: NodeId, node: u32 },
    Function { target: FunctionGraphTarget, node: u32 },
}

impl OwnerProperties {
    pub(super) fn label(&self, graph: &Graph) -> Option<String> {
        match self {
            Self::Material(id) => graph.node(*id).ok().map(crate::graph::node_label),
            Self::Pattern { owner, node } => super::pattern_graph(graph, *owner)?.nodes.iter().find(|n| n.id == *node).map(|n| tr(n.kind.label()).to_owned()),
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
    if node.def == "output" {
        background_output(app, ui, graph, node);
        return;
    }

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

fn background_output(app: &mut MaterialCraftApp, ui: &mut Ui, graph: GraphTarget, node: &Node) {
    use craft_ui::contract::{Bind, Props as _, Sizing};
    use craft_ui::text::TextField;
    use serde_json::json;

    let label = crate::graph::node_label(node);
    let events = TextField::new(tr("Node label"), Bind::given(label)).sizing(Sizing::FillWidth).show(ui).events;
    let target = |mut params: serde_json::Value| {
        params["document"] = json!(graph.document);
        params["graph"] = json!(graph.graph);
        params["id"] = json!(node.id);
        params
    };
    let _ = crate::edit_commit::send(app, &events, "graph.node.rename", |label| target(json!({"label": label})));
    let Some(definition) = materialcraft_engine::nodes::find("output") else { return };
    Text::new(tr(definition.description)).show(ui);
    super::section(ui, "base", tr("Base parameters"), |ui| {
        for parameter in BaseParameter::ALL {
            display_value(ui, parameter.label(), &parameter.value(&node.base));
        }
    });
    super::section(ui, "specific", tr("Specific parameters"), |ui| {
        for parameter in &definition.params {
            let value = node.params.get(parameter.id).unwrap_or(&parameter.default).clone();
            super::parameter::param_row_with(
                app,
                ui,
                node.id,
                parameter,
                value,
                false,
                materialcraft_engine::nodes::numeric_limits(&node.def, parameter).unwrap_or((f32::MIN, f32::MAX)),
                &mut |app, events| {
                    let _ = crate::edit_commit::send(app, events, "graph.node.param", |value| target(json!({"param": parameter.id, "value": value})));
                },
                &mut |_| {},
            );
        }
    });
}

pub(crate) fn display_value(ui: &mut Ui, label: &str, value: &Value) {
    super::caption::caption(ui, tr(label), false);
    let value = match value {
        Value::Function(_) | Value::PatternGraph(_) | Value::Gradient(_) | Value::Curve(_) => tr(value.type_name()).to_owned(),
        _ => crate::graph::value_text::value_text(value),
    };
    Text::new(value).show(ui);
}
