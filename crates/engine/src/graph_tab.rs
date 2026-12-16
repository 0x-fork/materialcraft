use crate::GraphTarget;
use materialcraft_core::{Graph, Package};

/// One tab: the graph it shows, with what the graph looked like when the tabs were last brought up to date, so a tab
/// follows its graph when graphs before it are removed, restored by undo, or renamed.
#[derive(Clone, Debug)]
pub(crate) struct GraphTab {
    pub(crate) target: GraphTarget,
    path: String,
    pub(crate) graphs: usize,
}

impl GraphTab {
    pub(crate) fn new(target: GraphTarget, package: &Package) -> Option<Self> {
        let path = package.graphs.get(target.graph)?.sbs_path();
        Some(Self { target, path, graphs: package.graphs.len() })
    }

    /// The tab after its package changed: at the graph of its path, else, while the package holds as many graphs as
    /// before, at its index under the graph's new name; `None` once its graph is gone.
    pub(crate) fn follow(mut self, package: &Package) -> Option<Self> {
        let count = package.graphs.len();
        let same = |graph: &Graph| {
            if graph.folder.is_empty() {
                return graph.name == self.path;
            }

            self.path.strip_prefix(&graph.folder).and_then(|rest| rest.strip_prefix('/')) == Some(graph.name.as_str())
        };

        if !package.graphs.get(self.target.graph).is_some_and(same) {
            match package.graphs.iter().position(same) {
                Some(index) => self.target.graph = index,
                None if count == self.graphs && self.target.graph < count => self.path = package.graphs[self.target.graph].sbs_path(),
                None => return None,
            }
        }

        self.graphs = count;
        Some(self)
    }
}
