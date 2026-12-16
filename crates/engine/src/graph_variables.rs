//! The variables a graph's nodes can read, for the suggestions of the graph search.

use crate::Session;
use materialcraft_nodes::function::{FunctionScope, SystemVariable};

/// The names of the system variables every node can read and of the open graph's inputs, in alphabetical order.
pub fn graph_variables(session: &Session) -> Vec<String> {
    let system = SystemVariable::ALL.into_iter().filter(|variable| variable.available_in(FunctionScope::Node)).map(|variable| variable.name().to_string());
    let inputs = session.graph().map(|graph| graph.exposed.iter().map(|input| input.id.clone()).collect()).unwrap_or_else(|_| Vec::new());
    let mut names: Vec<String> = system.chain(inputs).filter(|name| !name.is_empty()).collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    names
}
