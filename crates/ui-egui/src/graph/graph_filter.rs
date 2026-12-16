//! The material graph's search: while row 1's search field holds text, or its Node type filter a type, the nodes that
//! match keep their look and the others fade. The view and the selection stay as they are.

use super::graph_filter_query::GraphFilterQuery;
use crate::MaterialCraftApp;
use materialcraft_engine::{GraphTarget, NodeSearch, core::NodeId};
use std::collections::HashSet;

/// The search field's text and Node type filter, and the nodes they match.
#[derive(Debug, Default)]
pub(crate) struct GraphFilter {
    pub text: String,
    /// The definition the Node type filter keeps.
    pub kind: Option<String>,
    /// Reuse matching ids until the query, graph or revision changes.
    found: Option<(GraphFilterQuery, HashSet<NodeId>)>,
}

impl GraphFilter {
    /// Whether the field or the filter asks for anything.
    pub(super) fn active(&self) -> bool {
        self.kind.is_some() || !self.text.trim().is_empty()
    }

    /// The nodes the last `update` matched, or nothing while no search is on.
    pub(crate) fn matches(&self) -> Option<&HashSet<NodeId>> {
        self.found.as_ref().map(|(_, ids)| ids)
    }
}

/// Brings the matches up to date with the field, the filter and the open graph.
pub(super) fn update(app: &mut MaterialCraftApp) {
    let open = GraphTarget::active(&app.session);
    if app.graph.filter.found.as_ref().is_some_and(|(held, _)| held.graph != open) {
        // A previous graph’s type may be absent from this menu
        app.graph.filter.kind = None;
    }
    if !app.graph.filter.active() {
        app.graph.filter.found = None;
        return;
    }

    let query = GraphFilterQuery {
        search: NodeSearch::new(&app.graph.filter.text, app.ui.prefs.search_recursive, app.ui.prefs.search_fuzzy),
        kind: app.graph.filter.kind.clone(),
        graph: open,
        revision: app.session.revision(),
    };
    if app.graph.filter.found.as_ref().is_some_and(|(held, _)| *held == query) {
        return;
    }

    let Ok(graph) = app.session.graph() else {
        app.graph.filter.found = None;
        return;
    };

    let found = query.search.matches(&app.session.pkg, graph);
    let ids = graph
        .nodes
        .iter()
        .filter(|node| query.kind.as_ref().is_none_or(|kind| node.def == *kind))
        // Output identifiers are visible on cards but absent from engine search
        .filter(|node| found.contains(&node.id) || query.search.matches_text(&super::node_label(node)))
        .map(|node| node.id)
        .collect();

    app.graph.filter.found = Some((query, ids));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_rechecks_reused_node_ids_after_a_package_replacement() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        let id = app.session.graph_mut().unwrap().add_node("blur", [0.0; 2]);
        app.graph.filter.text = "blur".into();
        update(&mut app);
        assert!(app.graph.filter.matches().unwrap().contains(&id));

        let mut replacement = materialcraft_engine::new_session();
        assert_eq!(replacement.graph_mut().unwrap().add_node("uniform", [0.0; 2]), id);
        materialcraft_engine::file_cmds::replace_package(&mut app.session, replacement.pkg, None);
        update(&mut app);

        assert!(app.graph.filter.matches().unwrap().is_empty());
    }
}
