//! The graph toolbar's layered PSD export: node images of the open graph, computed at full size, as the layers of a
//! PSD file, optionally in folders.

use serde_json::Value as J;

use crate::commands::{CommandSpec, bad, has_graph};
use crate::{Result, Session, cmd};

const CMD: &str = "file.exportPsd";

pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "file.exportPsd",
        "Export layered PSD",
        [],
        None,
        "{path, layers: [{node, port?, name?} | {group, layers}]} writes the open graph's node images, computed at full size (the listed nodes and what they read only), as the layers of an 8-bit RGB PSD file, the first layer on top; a group is a folder of layers; a layer's name defaults to its node's",
        has_graph,
        export_psd
    )]
}

#[cfg(not(target_arch = "wasm32"))]
fn export_psd(session: &mut Session, parameters: &J) -> Result<J> {
    let path = crate::commands::strp(parameters, "path").ok_or_else(|| bad(CMD, "`path` is required"))?.to_string();
    let layers = parameters.get("layers").and_then(J::as_array).ok_or_else(|| bad(CMD, "`layers` is required"))?;
    let count = {
        let graph = session.graph()?;
        // Only the listed nodes and what they read are computed, at full size; a full cook keeps every node's image
        let decoder = session.resource_decoder();
        let mut options = session.evaluation_options(&decoder);
        options.only = Some(nodes(layers));
        let cooked = materialcraft_eval::cook(&session.pkg, session.graph, &options, &session.cache);
        let items = items(graph, &cooked, layers)?;
        let bytes = materialcraft_formats::encode_layered_psd(&items)?;
        materialcraft_formats::write_atomic(std::path::Path::new(&path), &bytes)?;
        layer_count(&items)
    };
    session.log(format!("Exported a layered PSD with {count} layer(s) to {path}"));
    Ok(serde_json::json!({"path": path, "layers": count}))
}

#[cfg(target_arch = "wasm32")]
fn export_psd(_: &mut Session, _: &J) -> Result<J> {
    Err(bad(CMD, "the browser cannot write the file to a path"))
}

/// The PSD items `layers` ask for, with the node images of `cooked`.
#[cfg(not(target_arch = "wasm32"))]
fn items<'a>(graph: &materialcraft_core::Graph, cooked: &'a materialcraft_eval::Cooked, layers: &[J]) -> Result<Vec<materialcraft_formats::PsdItem<'a>>> {
    use materialcraft_core::NodeId;
    use materialcraft_formats::PsdItem;

    layers
        .iter()
        .map(|layer| {
            if let Some(group) = layer.get("group").and_then(J::as_str) {
                let inner = layer.get("layers").and_then(J::as_array).map(Vec::as_slice).unwrap_or_default();
                return Ok(PsdItem::Group { name: group.to_string(), items: items(graph, cooked, inner)? });
            }
            let id = layer.get("node").and_then(J::as_u64).ok_or_else(|| bad(CMD, "a layer needs a `node` or a `group`"))?;
            let port = layer.get("port").and_then(J::as_u64).unwrap_or(0) as usize;
            let node = graph.node(NodeId(id)).map_err(|_| bad(CMD, format!("no node {id}")))?;
            if let Some(error) = cooked.nodes.get(&NodeId(id)).and_then(|result| result.error.as_ref()) {
                return Err(bad(CMD, format!("node {id} failed: {error}")));
            }
            let image = cooked.image(NodeId(id), port).ok_or_else(|| bad(CMD, format!("node {id} has no image at output {port}")))?;
            let name = crate::commands::strp(layer, "name").map_or_else(|| crate::graph_search_commands::node_name(node), str::to_string);
            Ok(PsdItem::Layer { name, image })
        })
        .collect()
}

/// The nodes `layers` name, folders' layers included.
#[cfg(not(target_arch = "wasm32"))]
fn nodes(layers: &[J]) -> Vec<materialcraft_core::NodeId> {
    layers
        .iter()
        .flat_map(|layer| match layer.get("layers").and_then(J::as_array) {
            Some(inner) => nodes(inner),
            None => layer.get("node").and_then(J::as_u64).map(materialcraft_core::NodeId).into_iter().collect(),
        })
        .collect()
}

/// How many layers `items` hold, folders not counted.
#[cfg(not(target_arch = "wasm32"))]
fn layer_count(items: &[materialcraft_formats::PsdItem<'_>]) -> usize {
    items
        .iter()
        .map(|item| match item {
            materialcraft_formats::PsdItem::Layer { .. } => 1,
            materialcraft_formats::PsdItem::Group { items, .. } => layer_count(items),
        })
        .sum()
}
