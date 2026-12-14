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
        || node.instance.as_ref().is_some_and(|instance| has(&instance.graph))
        || node.bindings.values().any(|input| has(input))
        || variables(node).any(has)
}

/// The variables the node's functions read: the names their get operations take.
fn variables(node: &Node) -> impl Iterator<Item = &str> {
    let params = node.params.values().filter_map(|value| if let Value::Function(function) = value { Some(function.as_ref()) } else { None });
    node.base.functions.values().chain(node.functions.values()).chain(params).flat_map(|function: &FunctionGraph| {
        function.nodes.iter().filter(|node| node.op.starts_with("get_")).filter_map(|node| match &node.value {
            Some(Value::Text(name)) => Some(name.as_str()),
            _ => None,
        })
    })
}

/// The clean-up command of the graph toolbar's Remove unused nodes menu.
pub(crate) fn cleanup_specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "graph.removeUnused",
        "Remove unused nodes",
        [],
        None,
        "{functions?: bool} removes the nodes of the open graph that feed no output node; with functions, also the function nodes that feed no function output in the graph's parameter functions; one undo step",
        has_graph,
        remove_unused
    )]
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
