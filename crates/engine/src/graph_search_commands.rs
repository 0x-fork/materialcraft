//! Search in the graph (the nodes of the open graph whose name, a variable they read, or UID matches) and removing the
//! nodes that feed no output.

use serde_json::{Value as J, json};

use materialcraft_core::{FunctionGraph, Node, NodeId};

use crate::commands::{CommandSpec, bad, has_graph, strp};
use crate::{NodeSearch, Result, Session, cmd};

pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "graph.find",
        "Search in the graph",
        [],
        None,
        "{query, type?: node definition id, recursive?: bool, fuzzy?: bool} selects the nodes of the open graph whose name (label or node type), a variable they read (an input they are bound to or a function reads) or UID (node id) matches the query; type keeps only nodes of that definition; recursive also matches a node by the nodes inside it (its functions, its FX-Map, the graph it instances); fuzzy matches a name that holds the query's letters in order, with others between them; returns their ids",
        has_graph,
        find
    )]
}

fn find(session: &mut Session, parameters: &J) -> Result<J> {
    let query = strp(parameters, "query").map(str::trim).unwrap_or_default();
    let kind = strp(parameters, "type").filter(|kind| !kind.is_empty());
    if query.is_empty() && kind.is_none() {
        return Err(bad("graph.find", "a query or a node type is required"));
    }

    let mode = |name| parameters.get(name).and_then(J::as_bool).unwrap_or(false);
    let graph = session.graph()?;
    let found = NodeSearch::new(query, mode("recursive"), mode("fuzzy")).matches(&session.pkg, graph);
    let ids: Vec<NodeId> = graph.nodes.iter().filter(|node| kind.is_none_or(|kind| node.def == kind) && found.contains(&node.id)).map(|node| node.id).collect();
    session.selection.clone_from(&ids);
    session.annotation_selection = None;
    Ok(json!({"ids": ids.iter().map(|id| id.0).collect::<Vec<_>>()}))
}

/// The clean-up commands of the graph toolbar: Remove unused nodes (and Tools > Clean), and Reset > Reset all.
pub(crate) fn cleanup_specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "graph.removeUnused",
            "Remove unused nodes",
            [],
            None,
            "{functions?: bool} removes the nodes of the open graph that feed no output node; with functions, also the function nodes that feed no function output in the graph's parameter functions; one undo step; the Console lists what was removed",
            has_graph,
            remove_unused
        ),
        cmd!(
            "graph.resetComputed",
            "Reset all",
            [],
            None,
            "{} drops every computed node image and timing, so the node thumbnails clear and the open graph is computed again; the package does not change",
            has_graph,
            reset_computed
        ),
    ]
}

/// Drops the cooked results and the cache behind them, and asks for a new cook of the open graph.
fn reset_computed(session: &mut Session, _: &J) -> Result<J> {
    session.cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    session.clear_preview_results();
    session.dirty = true;

    // Results a running cook still delivers belong to the old epoch and are dropped
    session.cook_epoch = session.cook_epoch.wrapping_add(1);
    Ok(json!({}))
}

/// The name a Console line gives `node`: its label, else the graph it instances, else its definition's label.
pub(crate) fn node_name(node: &Node) -> String {
    if !node.label.is_empty() {
        return node.label.clone();
    }

    node.instance
        .as_ref()
        .map(|instance| instance.graph.clone())
        .or_else(|| materialcraft_nodes::find(&node.def).map(|definition| definition.label.to_string()))
        .unwrap_or_else(|| node.def.clone())
}

fn remove_unused(session: &mut Session, parameters: &J) -> Result<J> {
    let functions = parameters.get("functions").and_then(J::as_bool).unwrap_or(false);
    let graph = session.graph()?;
    if graph.function.is_some() {
        return Err(bad("graph.removeUnused", "a function graph has no output nodes to keep"));
    }

    let outputs: Vec<NodeId> = graph.nodes.iter().filter(|node| node.def == "output").map(|node| node.id).collect();
    if outputs.is_empty() {
        return Err(bad("graph.removeUnused", "the graph has no output node, so every node would count as unused"));
    }

    let index = materialcraft_core::GraphIndex::new(graph);
    let used: std::collections::HashSet<NodeId> = outputs.iter().flat_map(|output| index.upstream(*output)).chain(outputs.iter().copied()).collect();
    let unused: std::collections::HashSet<NodeId> = graph.nodes.iter().map(|node| node.id).filter(|id| !used.contains(id)).collect();
    let function_nodes = if functions { graph.functions().map(unused_function_nodes).map(|ids| ids.len()).sum() } else { 0 };
    if unused.is_empty() && function_nodes == 0 {
        return Ok(json!({"nodes": 0, "functionNodes": 0}));
    }

    let graph_name = graph.display_name().to_string();
    let lines: Vec<String> = graph
        .nodes
        .iter()
        .filter(|node| unused.contains(&node.id))
        .map(|node| format!("Removed unused node {} ({}) from {graph_name}", node_name(node), node.id.0))
        .collect();

    session.edit("Remove unused nodes", |session| {
        let graph = session.graph_mut()?;
        graph.retain_nodes(|id| !unused.contains(&id));
        if functions {
            for function in graph.functions_mut() {
                let drop = unused_function_nodes(function);
                function.nodes.retain(|node| !drop.contains(&node.id));
            }
        }
        session.selection.retain(|id| !unused.contains(id));
        if session.view2d.node.is_some_and(|node| unused.contains(&node)) {
            session.view2d.node = None;
        }
        Ok(())
    })?;
    for line in lines {
        session.log(line);
    }
    if function_nodes > 0 {
        session.log(format!("Removed {function_nodes} unused function node(s) from the parameter functions of {graph_name}"));
    }
    Ok(json!({"nodes": unused.len(), "functionNodes": function_nodes}))
}

/// The nodes of `function` its output does not read, directly or through other nodes; none for a function without
/// an output.
fn unused_function_nodes(function: &FunctionGraph) -> std::collections::HashSet<u32> {
    let Some(output) = function.output else { return Default::default() };
    let mut used = std::collections::HashSet::from([output]);
    let mut stack = vec![output];
    while let Some(id) = stack.pop() {
        for input in function.node(id).into_iter().flat_map(|node| node.inputs.iter().flatten()) {
            if used.insert(*input) {
                stack.push(*input);
            }
        }
    }
    function.nodes.iter().map(|node| node.id).filter(|id| !used.contains(id)).collect()
}
