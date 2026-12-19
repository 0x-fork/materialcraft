use crate::{Cooked, identifier};
use materialcraft_core::{ComponentUsage, Graph, Node, NodeId};

pub fn output_usage(node: &Node) -> &'static str {
    ComponentUsage::from_index(node.primary_usage_index()).id
}
use craft_texture::Image;

/// The graph's output nodes with their usage id and image, in node order
pub fn outputs<'c>(graph: &Graph, cooked: &'c Cooked) -> Vec<(NodeId, &'static str, String, Option<&'c Image>)> {
    graph.nodes.iter().filter(|n| n.def == "output").map(|n| (n.id, output_usage(n), identifier(n), cooked.image(n.id, 0))).collect()
}
