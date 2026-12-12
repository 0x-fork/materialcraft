use crate::{Cooked, NodeOutput, Options, cook_reuse::CookReuse, prepared_graph::PreparedGraph};
use materialcraft_core::NodeId;
use std::collections::BTreeMap;

/// Consumers are counted after pruning. With parallel branches only a completed
/// consumer decrements its inputs, under the same lock as publication of its result.
#[derive(Default)]
pub(crate) struct Readers {
    counts: BTreeMap<NodeId, usize>,
}

impl Readers {
    pub fn new(graph: &PreparedGraph<'_>, options: &Options<'_>) -> Self {
        let mut counts = BTreeMap::new();
        if options.editor.is_some() || options.replay || (options.depth > 0 && options.blur_executor.is_some() && options.only.is_some()) {
            for &id in &graph.order {
                counts.entry(id).or_default();
                for edge in graph.dependencies(id) {
                    *counts.entry(edge.from).or_default() += 1;
                }
            }
            if let Some(roots) = &options.only
                && !(options.replay && options.observer.is_some())
            {
                for root in roots {
                    counts.remove(root);
                }
            }
        }
        Self { counts }
    }
    pub fn finish(&mut self, graph: &PreparedGraph<'_>, options: &Options<'_>, id: NodeId, cooked: &mut Cooked, reuse: &CookReuse) {
        if self.counts.is_empty() {
            return;
        }
        for edge in graph.dependencies(id) {
            let Some(left) = self.counts.get_mut(&edge.from) else { continue };
            *left -= 1;
            if *left == 0 {
                Self::retire(options, edge.from, cooked, reuse);
            }
        }
        if self.counts.get(&id) == Some(&0) {
            Self::retire(options, id, cooked, reuse);
        }
    }
    fn retire(options: &Options<'_>, id: NodeId, cooked: &mut Cooked, reuse: &CookReuse) {
        let Some(result) = cooked.nodes.get_mut(&id) else { return };
        if result.error.is_some() {
            return;
        }
        if let Some(editor) = &options.editor {
            if editor.retire(id, result) {
                reuse.release(result.key);
            }
        } else if result.outputs.iter().any(|port| matches!(port, NodeOutput::Device(_) | NodeOutput::DeviceValue(_))) {
            reuse.release(result.key);
            cooked.nodes.remove(&id);
        }
    }
}
