//! Search in the graph: the nodes of the open graph whose name, a variable they read, or UID matches.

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
