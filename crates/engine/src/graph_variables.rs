//! The variables a graph's nodes can read, for the suggestions of the graph search.

use crate::{SelectionTarget, Session};
use materialcraft_core::{FunctionGraph, Value};
use materialcraft_nodes::function::{FunctionScope, SystemVariable};

/// The names of the system variables every node can read and of the open graph's inputs, in alphabetical order.
pub fn graph_variables(session: &Session) -> Vec<String> {
    search_variables(session, None)
}

/// System variables, graph inputs and variable names used in the active editor.
pub fn search_variables(session: &Session, target: Option<&SelectionTarget>) -> Vec<String> {
    let scope = match target {
        Some(SelectionTarget::Function(target)) => crate::function_variables::variable_scope(target, session),
        Some(SelectionTarget::Pattern(_)) => FunctionScope::FxMap,
        None => FunctionScope::Node,
    };

    let mut names: Vec<_> =
        SystemVariable::ALL.into_iter().filter(|variable| variable.available_in(scope)).map(|variable| variable.name().to_owned()).collect();
    if let Ok(graph) = session.graph() {
        names.extend(graph.exposed.iter().map(|input| input.id.clone()));
        let owner = target.and_then(|target| match target {
            SelectionTarget::Function(function) => function.owner(),
            SelectionTarget::Pattern(owner) => Some(*owner),
        });
        if let Some(node) = owner.and_then(|owner| graph.node(owner).ok()) {
            names.extend(node.input_values.keys().cloned());
        }
    }

    let mut add_function = |function: &FunctionGraph| {
        names.extend(function.nodes.iter().filter_map(crate::function_variables::variable_name).map(str::to_owned));
    };

    match target {
        Some(SelectionTarget::Function(target)) => {
            if let Ok(function) = target.current(session) {
                add_function(function);
            }
        }
        Some(SelectionTarget::Pattern(owner)) => {
            if let Ok(pattern) = SelectionTarget::pattern(session, *owner) {
                for value in pattern.nodes.iter().flat_map(|node| node.parameters.values()) {
                    if let Value::Function(function) = value {
                        add_function(function);
                    }
                }
            }
        }
        None => {}
    }

    names.retain(|name| !name.is_empty());
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    names
}
