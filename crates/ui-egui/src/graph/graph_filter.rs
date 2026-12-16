//! The material graph's search: while row 1's search field holds text, or its Node type filter a type, the nodes that
//! match keep their look and the others fade. The view and the selection stay as they are.

use crate::MaterialCraftApp;
use materialcraft_engine::{GraphTarget, NodeSearch, core::NodeId};
use std::collections::HashSet;

/// What the matches were worked out for: the query, the graph and its revision.
#[derive(Clone, Debug, PartialEq)]
struct Query {
    search: NodeSearch,
    kind: Option<String>,
    graph: GraphTarget,
    revision: u64,
}

/// The search field's text and Node type filter, and the nodes they match.
#[derive(Debug, Default)]
pub(crate) struct GraphFilter {
    pub text: String,
    /// The definition the Node type filter keeps.
    pub kind: Option<String>,
    /// Kept until the query, the graph or its revision changes, so a resting search costs nothing per frame
    found: Option<(Query, HashSet<NodeId>)>,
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
        // The menu lists the open graph's types, so a type of the last graph could not be seen or unpicked there
        app.graph.filter.kind = None;
    }
    if !app.graph.filter.active() {
        app.graph.filter.found = None;
        return;
    }
    let query = Query {
        search: NodeSearch::new(&app.graph.filter.text, app.ui.prefs.search_recursive, app.ui.prefs.search_fuzzy),
        kind: app.graph.filter.kind.clone(),
        graph: open,
        revision: app.session.revision(),
    };
    if app.graph.filter.found.as_ref().is_some_and(|(held, _)| *held == query) {
        return;
    }
    let Ok(graph) = app.session.graph() else { return };
    let found = query.search.matches(&app.session.pkg, graph);
    let ids = graph
        .nodes
        .iter()
        .filter(|node| query.kind.as_ref().is_none_or(|kind| node.def == *kind))
        // The name on the card counts too: an output shows its identifier, which the engine's search does not read
        .filter(|node| found.contains(&node.id) || query.search.matches_text(&super::node_label(node)))
        .map(|node| node.id)
        .collect();
    app.graph.filter.found = Some((query, ids));
}
