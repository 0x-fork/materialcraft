//! Reuse an editor result only when its entire input chain is unchanged.
use materialcraft_core::{Graph, GraphIndex, Node, NodeId, Package};
use std::{collections::BTreeSet, sync::Arc};

pub(crate) fn unchanged(old: &Package, new: &Package, graph: usize) -> BTreeSet<NodeId> {
    let (Some(before), Some(after)) = (old.graphs.get(graph), new.graphs.get(graph)) else { return BTreeSet::new() };
    // A changed library can affect instances through nested graphs. Avoid walking
    // the dependency tree when snapshots share the same immutable packages.
    if old.name != new.name
        || old.version != new.version
        || old.format_version != new.format_version
        || old.resources != new.resources
        || old.dependencies.len() != new.dependencies.len()
        || old.dependencies.iter().any(|(name, source)| {
            new.dependencies
                .get(name)
                .is_none_or(|other| !Arc::ptr_eq(source, other) && !(unreferenced_mirror(old, name, source) && unreferenced_mirror(new, name, other)))
        })
        || old.graphs.len() != new.graphs.len()
        || old.graphs.iter().zip(&new.graphs).enumerate().any(|(i, (a, b))| i != graph && !std::ptr::eq(&**a, &**b) && a != b)
        || !same_settings(before, after)
    {
        return BTreeSet::new();
    }

    let Some((previous, _)) = indexed(before) else { return BTreeSet::new() };
    let Some((current, order)) = indexed(after) else { return BTreeSet::new() };
    let mut clean = BTreeSet::new();
    for id in order {
        let (Some(a), Some(b)) = (previous.node(id), current.node(id)) else { continue };
        let inputs = current.incoming(id);
        if same_node(a, b) && previous.incoming(id) == inputs && inputs.iter().all(|edge| clean.contains(&edge.from)) {
            clean.insert(id);
        }
    }
    clean
}

// refresh_links publishes a new copy of the active file under its own path on
// every edit. Only a real instance reference makes that registry entry an input.
fn unreferenced_mirror(package: &Package, path: &str, source: &Package) -> bool {
    source.name == package.name
        && source.graphs == package.graphs
        && source.resources == package.resources
        && !std::iter::once(package)
            .chain(package.dependencies.values().map(AsRef::as_ref))
            .flat_map(|p| &p.graphs)
            .flat_map(|g| g.instances())
            .any(|instance| instance.package == path)
}

fn indexed(graph: &Graph) -> Option<(GraphIndex<'_>, Vec<NodeId>)> {
    let index = GraphIndex::new(graph);
    let order = index.topo_order();
    // Cycles and duplicate node IDs both shorten the order.
    if order.len() != graph.nodes.len() {
        return None;
    }
    let mut inputs = BTreeSet::new();
    for edge in &graph.connections {
        if index.node(edge.from).is_none() || index.node(edge.to).is_none() || !inputs.insert((edge.to, &edge.to_port)) {
            return None;
        }
    }
    Some((index, order))
}

fn same_node(a: &Node, b: &Node) -> bool {
    a.def == b.def
        && a.instance == b.instance
        && a.params == b.params
        && a.bindings == b.bindings
        && a.functions == b.functions
        && a.input_values == b.input_values
        && a.base == b.base
        && a.disabled == b.disabled
}

fn same_settings(a: &Graph, b: &Graph) -> bool {
    a.name == b.name
        && a.folder == b.folder
        && a.function == b.function
        && a.function_type == b.function_type
        && a.size == b.size
        && a.absolute_output_size == b.absolute_output_size
        && a.relative_output_size == b.relative_output_size
        && a.output_size_function == b.output_size_function
        && a.format == b.format
        && a.seed == b.seed
        && a.seed_mode == b.seed_mode
        && a.seed_function == b.seed_function
        && a.pixel_ratio == b.pixel_ratio
        && a.pixel_ratio_mode == b.pixel_ratio_mode
        && a.tiling == b.tiling
        && a.tiling_mode == b.tiling_mode
        && a.physical_size == b.physical_size
        && a.exposed == b.exposed
        && a.inputs == b.inputs
        && a.presets == b.presets
        && a.input_images == b.input_images
        && a.input_images_linear == b.input_images_linear
        && a.input_images_from_file == b.input_images_from_file
        && a.attributes == b.attributes
}

#[cfg(test)]
mod tests {
    use super::*;
    use materialcraft_core::{Resource, Result};

    fn branches() -> Result<(Package, [NodeId; 4])> {
        let mut package = Package::new("preview");
        let mut graph = Graph::new("main");
        let source = graph.add_node("uniform", [0.0; 2]);
        let other = graph.add_node("uniform", [0.0; 2]);
        let filter = graph.add_node("blur", [0.0; 2]);
        let output = graph.add_node("output", [0.0; 2]);
        graph.connect(source, "output", filter, "input")?;
        graph.connect(filter, "output", output, "input")?;
        package.graphs.push(graph);
        Ok((package, [source, other, filter, output]))
    }

    #[test]
    fn published_document_snapshot_does_not_invalidate_an_independent_branch() -> Result<()> {
        let (mut old, [source, other, _, _]) = branches()?;
        old.dependencies.insert("current.sbs".into(), Arc::new(old.clone()));
        let mut new = old.clone();
        new.graphs[0].node_mut(source)?.base.seed += 1;
        let mut snapshot = new.clone();
        snapshot.dependencies.clear();
        new.dependencies.insert("current.sbs".into(), Arc::new(snapshot));
        assert_eq!(unchanged(&old, &new, 0), BTreeSet::from([other]));
        Ok(())
    }

    #[test]
    fn edit_invalidates_only_consumers_and_ignores_layout() -> Result<()> {
        let (old, [source, other, _, _]) = branches()?;
        let mut new = old.clone();
        let graph = &mut new.graphs[0];
        graph.node_mut(other)?.label = "Moved".into();
        graph.node_mut(other)?.pos = [10.0; 2];
        graph.node_mut(source)?.base.seed += 1;
        assert_eq!(unchanged(&old, &new, 0), BTreeSet::from([other]));
        Ok(())
    }

    #[test]
    fn replacing_or_removing_a_wire_invalidates_the_destination_and_its_consumers() -> Result<()> {
        let (old, [source, other, filter, _]) = branches()?;
        let mut new = old.clone();
        new.graphs[0].connect(other, "output", filter, "input")?;
        let sources = BTreeSet::from([source, other]);
        assert_eq!(unchanged(&old, &new, 0), sources);
        new.graphs[0].disconnect(filter, "input");
        assert_eq!(unchanged(&old, &new, 0), sources);
        assert_eq!(unchanged(&new, &old, 0), sources);
        Ok(())
    }

    #[test]
    fn cycle_prevents_partial_reuse_even_on_an_independent_branch() -> Result<()> {
        let (old, [_, _, filter, _]) = branches()?;
        let mut new = old.clone();
        new.graphs[0].connections[0].from = filter;
        assert!(unchanged(&old, &new, 0).is_empty());
        Ok(())
    }

    #[test]
    fn changed_graph_context_or_source_package_invalidates_all_branches() -> Result<()> {
        let (mut old, _) = branches()?;
        old.graphs.push(Graph::new("nested"));
        old.dependencies.insert("library".into(), Arc::new(Package::new("library")));
        let mut new = old.clone();
        new.graphs[0].seed += 1;
        assert!(unchanged(&old, &new, 0).is_empty());
        let mut new = old.clone();
        new.graphs[1].size = [5; 2];
        assert!(unchanged(&old, &new, 0).is_empty());
        let mut new = old.clone();
        new.resources.push(Resource::new("image", "image.png", Default::default()));
        assert!(unchanged(&old, &new, 0).is_empty());
        let mut new = old.clone();
        new.dependencies.insert("library".into(), Arc::new(Package::new("replacement")));
        assert!(unchanged(&old, &new, 0).is_empty());
        Ok(())
    }
}
