use super::Shown;
use crate::MaterialCraftApp;
use materialcraft_engine::{GraphTab, GraphTarget, core::NodeId};

/// The chosen port keeps its last cooked image while another document supplies the editor canvas.
pub(super) struct PinnedImage {
    graph: GraphTab,
    target: Option<(NodeId, usize)>,
    pub(super) name: Option<String>,
    pub(super) image: Option<Shown>,
}

pub(crate) fn active_target(app: &MaterialCraftApp) -> Option<(NodeId, usize)> {
    (graph(app) == GraphTarget::active(&app.session)).then(|| target(app)).flatten()
}

pub(super) fn target(app: &MaterialCraftApp) -> Option<(NodeId, usize)> {
    app.view2d.pinned.as_ref().map_or_else(|| app.session.view2d_target(), |pin| pin.target)
}

pub(crate) fn pinned_graph(app: &MaterialCraftApp) -> Option<usize> {
    let pin = app.view2d.pinned.as_ref()?;
    (pin.graph.target.document == app.session.document_id && pin.target.is_some()).then_some(pin.graph.target.graph)
}

pub(crate) fn is_pinned(app: &MaterialCraftApp) -> bool {
    app.view2d.pinned.is_some()
}

pub(super) fn graph(app: &MaterialCraftApp) -> GraphTarget {
    app.view2d.pinned.as_ref().map_or_else(|| GraphTarget::active(&app.session), |pin| pin.graph.target)
}

pub(crate) fn toggle_pin(app: &mut MaterialCraftApp) -> bool {
    if app.view2d.pinned.take().is_some() {
        return false;
    }
    let Some(graph) = GraphTab::new(GraphTarget::active(&app.session), &app.session.pkg) else { return false };
    app.view2d.pinned = Some(PinnedImage { graph, target: app.session.view2d_target(), name: super::image_name(app), image: Shown::current(app) });
    true
}

pub(crate) fn refresh_pin(app: &mut MaterialCraftApp, command: &str) {
    let Some(mut pin) = app.view2d.pinned.take() else { return };
    if command == "file.reload" && pin.graph.target.document == app.session.document_id {
        pin.graph.package_replaced();
    }
    let Ok(package) = pin.graph.target.package(&app.session) else { return };
    let Some(graph) = pin.graph.follow(package) else { return };
    if let Some((node, port)) = pin.target {
        if !graph.target.get(&app.session).is_ok_and(|g| g.node(node).is_ok()) {
            return;
        }
        if graph.target == GraphTarget::active(&app.session) {
            pin.name = super::source_name(app, node, port);
        }
    }
    pin.graph = graph;
    app.view2d.pinned = Some(pin);
}

#[cfg(test)]
mod tests {
    use super::*;
    use materialcraft_engine::core::Value;
    use serde_json::json;

    #[test]
    fn pinned_2d_port_keeps_its_image_across_selection_and_graph_changes() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        let graph = app.session.graph_mut().unwrap();
        graph.size = [4; 2];
        let red = graph.add_node("uniform", [0.0; 2]);
        graph.node_mut(red).unwrap().params.insert("color".into(), Value::Color([1.0, 0.0, 0.0, 1.0]));
        let blue = graph.add_node("uniform", [50.0; 2]);
        graph.node_mut(blue).unwrap().params.insert("color".into(), Value::Color([0.0, 0.0, 1.0, 1.0]));
        app.session.selection = vec![red];
        app.session.cook();
        let original = Shown::current(&app).unwrap();
        assert!(toggle_pin(&mut app));
        app.run("graph.select", json!({"ids":[blue]})).unwrap();
        assert_eq!(Shown::current(&app).unwrap().key, original.key);
        app.run("file.new", json!({"name":"Other","template":"empty"})).unwrap();
        assert_eq!(Shown::current(&app).unwrap().key, original.key);
        let source = pinned_graph(&app).unwrap();
        app.session.pkg.graphs[source].node_mut(red).unwrap().params.insert("color".into(), Value::Color([0.0, 1.0, 0.0, 1.0]));
        let background = app.session.cook_full(source);
        app.session.accept_preview(materialcraft_engine::PreviewCook {
            graph: app.session.graph,
            materials: [(source, background)].into(),
            ..Default::default()
        });
        assert_ne!(Shown::current(&app).unwrap().key, original.key, "a new cook of the pinned background port reaches the preview");
        assert!(!toggle_pin(&mut app));
        assert!(Shown::current(&app).is_none());
        app.run("graph.open", json!({"graph":0})).unwrap();
        app.run("graph.select", json!({"ids":[blue]})).unwrap();
        app.session.cook();
        assert_ne!(Shown::current(&app).unwrap().key, original.key);
    }
}
