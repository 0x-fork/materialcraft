//! The search of a material graph's nodes.

use materialcraft_core::{FunctionGraph, FunctionNode, Graph, Node, NodeId, Package, Value};
use std::collections::{HashMap, HashSet};

/// How many graphs deep a recursive search looks, which a file that nests its graphs without end cannot pass.
const MAX_DEPTH: usize = 32;

/// What to search a graph's nodes for, and how.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeSearch {
    /// Lowercase, without the blanks around it
    query: String,
    /// A node also matches when a node inside it does: in its functions, its FX-Map or the graph it instances
    recursive: bool,
    /// A text matches when it holds the query's letters in their order, with others between them
    fuzzy: bool,
}

/// The graphs a recursive search has looked into, by package and place, and whether a node in them matches.
type Seen = HashMap<(usize, usize), bool>;

impl NodeSearch {
    pub fn new(query: &str, recursive: bool, fuzzy: bool) -> Self {
        Self { query: query.trim().to_lowercase(), recursive, fuzzy }
    }

    /// Whether `text` matches: it holds the query or, in fuzzy mode, the query's letters in order.
    pub fn matches_text(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        if text.contains(&self.query) {
            return true;
        }
        let mut letters = text.chars();
        self.fuzzy && self.query.chars().filter(|letter| !letter.is_whitespace()).all(|wanted| letters.any(|letter| letter == wanted))
    }

    /// The nodes of `graph`, a graph of `package`, whose name (label or node type), a variable they read or UID
    /// matches. An empty query matches every node.
    pub fn matches(&self, package: &Package, graph: &Graph) -> HashSet<NodeId> {
        let mut seen = Seen::new();
        let found =
            |node: &&Node| node.id.0.to_string() == self.query || self.node(node) || self.recursive && self.inside(package, package, node, &mut seen, 0);
        graph.nodes.iter().filter(found).map(|node| node.id).collect()
    }

    fn node(&self, node: &Node) -> bool {
        self.query.is_empty() || names(node).any(|name| self.matches_text(name)) || variables(node).any(|name| self.matches_text(name))
    }

    /// Whether a node inside `node` matches. `current` is the package that holds it and `registry` the open one, which
    /// keeps the packages every instance refers to.
    fn inside(&self, registry: &Package, current: &Package, node: &Node, seen: &mut Seen, depth: usize) -> bool {
        if depth >= MAX_DEPTH {
            return false;
        }
        if functions(node).any(|function| self.function(function, depth)) || patterns(node).any(|name| self.matches_text(name)) {
            return true;
        }

        let source = match &node.instance {
            Some(instance) if !instance.package.is_empty() => registry.dependencies.get(&instance.package).map(AsRef::as_ref),
            _ => Some(current),
        };
        let Some((package, (index, graph))) = source.zip(instanced(node)).and_then(|(package, name)| Some((package, package.graph_by_name(name)?))) else {
            return false;
        };

        let key = (std::ptr::from_ref(package) as usize, index);
        if let Some(found) = seen.get(&key) {
            return *found;
        }
        // A graph that instances itself finds this and looks no further
        seen.insert(key, false);
        let found = graph.nodes.iter().any(|node| self.node(node) || self.inside(registry, package, node, seen, depth + 1))
            || graph.function.as_ref().is_some_and(|function| self.function(function, depth + 1));
        seen.insert(key, found);
        found
    }

    /// Whether a node of `function`, or of a function it calls, matches.
    fn function(&self, function: &FunctionGraph, depth: usize) -> bool {
        let matches = |node: &FunctionNode| {
            self.matches_text(materialcraft_nodes::function::node_label(node))
                || matches!(&node.value, Some(Value::Text(name)) if self.matches_text(name))
                || matches!(&node.source, Some(Ok(source)) if self.function(source, depth + 1))
        };
        depth < MAX_DEPTH && function.nodes.iter().any(matches)
    }
}

/// The name of the graph `node` instances.
fn instanced(node: &Node) -> Option<&str> {
    node.instance.as_ref().map(|instance| instance.graph.as_str()).or_else(|| match node.params.get("graph") {
        Some(Value::Text(name)) => Some(name.as_str()),
        _ => None,
    })
}

/// The names a node goes by: its label, its node type and the graph it instances.
fn names(node: &Node) -> impl Iterator<Item = &str> {
    let definition = materialcraft_nodes::find(&node.def).map(|definition| definition.label);
    let instance = node.instance.iter().flat_map(|instance| [instance.graph.as_str(), instance.label.as_str()]);
    [node.label.as_str(), node.def.as_str()].into_iter().chain(definition).chain(instance)
}

/// The variables a node reads: the inputs it is bound to, and the names its functions' get operations take.
fn variables(node: &Node) -> impl Iterator<Item = &str> {
    let read = functions(node).flat_map(|function| &function.nodes).filter(|node| node.op.starts_with("get_")).filter_map(|node| match &node.value {
        Some(Value::Text(name)) => Some(name.as_str()),
        _ => None,
    });
    node.bindings.values().map(String::as_str).chain(read)
}

/// The functions a node holds: its own, its parameters' and those of its FX-Map's nodes.
fn functions(node: &Node) -> impl Iterator<Item = &FunctionGraph> {
    node.base.functions.values().chain(node.functions.values()).chain(node.params.values().flat_map(parameter_functions))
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

/// The names of a node's FX-Map nodes.
fn patterns(node: &Node) -> impl Iterator<Item = &'static str> {
    node.params
        .values()
        .filter_map(|value| if let Value::PatternGraph(pattern) = value { Some(pattern) } else { None })
        .flat_map(|pattern| pattern.nodes.iter().map(|node| node.kind.label()))
}
