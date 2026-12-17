use materialcraft_engine::core::NodeId;

/// A layer: a node's first output image, under the node's name.
#[derive(Clone)]
pub(super) struct PsdLayer {
    pub(super) node: NodeId,
    pub(super) name: String,
}
