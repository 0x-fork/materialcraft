//! Search in the graph (the nodes of the open graph whose name, a variable they read, or UID matches) and removing the
//! nodes that feed no output.

use serde_json::{Value as J, json};

use materialcraft_core::{FunctionGraph, Node, NodeId, Value};

use crate::commands::{CommandSpec, bad, has_graph, strp};
use crate::{Result, Session, cmd};

pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "graph.find",
        "Search in the graph",
        [],
        None,
        "{query, type?: node definition id} selects the nodes of the open graph whose name (label or node type), a variable they read (an input they are bound to or a function reads) or UID (node id) matches the query; type keeps only nodes of that definition; returns their ids",
        has_graph,
        find
    )]
}

fn find(session: &mut Session, parameters: &J) -> Result<J> {
    let query = strp(parameters, "query").map(str::trim).unwrap_or_default().to_lowercase();
    let kind = strp(parameters, "type").filter(|kind| !kind.is_empty());
    if query.is_empty() && kind.is_none() {
        return Err(bad("graph.find", "a query or a node type is required"));
    }

    let graph = session.graph()?;
    let ids: Vec<NodeId> = graph.nodes.iter().filter(|node| kind.is_none_or(|kind| node.def == kind) && matches(node, &query)).map(|node| node.id).collect();
    session.selection.clone_from(&ids);
    session.annotation_selection = None;
    Ok(json!({"ids": ids.iter().map(|id| id.0).collect::<Vec<_>>()}))
}

/// Whether `node` matches the lowercase `query`: an empty query matches every node.
fn matches(node: &Node, query: &str) -> bool {
    if query.is_empty() || node.id.0.to_string() == query {
        return true;
    }
    let has = |text: &str| text.to_lowercase().contains(query);
    let definition = materialcraft_nodes::find(&node.def).map(|definition| definition.label);
    has(&node.label)
        || has(&node.def)
        || definition.is_some_and(has)
        || node.instance.as_ref().is_some_and(|instance| has(&instance.graph) || has(&instance.label))
        || node.bindings.values().any(|input| has(input))
        || variables(node).any(has)
}

/// The variables the node's functions read: the names their get operations take, in its own functions, its parameter
/// functions and the parameter functions of its FX-Map pattern nodes.
fn variables(node: &Node) -> impl Iterator<Item = &str> {
    let params = node.params.values().flat_map(parameter_functions);
    node.base.functions.values().chain(node.functions.values()).chain(params).flat_map(|function: &FunctionGraph| {
        function.nodes.iter().filter(|node| node.op.starts_with("get_")).filter_map(|node| match &node.value {
            Some(Value::Text(name)) => Some(name.as_str()),
            _ => None,
        })
    })
}

/// The functions a parameter value holds: a function, or the parameter functions of a pattern graph's nodes.
fn parameter_functions(value: &Value) -> Vec<&FunctionGraph> {
    fn function(value: &Value) -> Option<&FunctionGraph> {
        if let Value::Function(function) = value { Some(function.as_ref()) } else { None }
    }
    match value {
        Value::PatternGraph(pattern) => pattern.nodes.iter().flat_map(|node| node.parameters.values()).filter_map(function).collect(),
        value => function(value).into_iter().collect(),
    }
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
    session.cooked = Default::default();
    session.material_cooked.clear();
    session.cooked_graph = None;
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
