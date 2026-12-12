//! Only editor cooks can trade full intermediates for small node pictures. A compact
//! picture is never a kernel input or a cache hit for a full-resolution request.
use crate::{Cache, Cooked, NodeOutput, NodeResult, Options, PreviewSampling};
use craft_texture::Image;
use materialcraft_core::{EvaluationEnvironment, NodeId, Package};
use materialcraft_nodes::atomic::{BlurExecutor, MaterialImage, MaterialPlane};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock, Weak};

pub const NODE_FACE_SIDE: u32 = 96;
type Decoder = dyn Fn(&str) -> Option<Image> + Send + Sync;

// No reference to an earlier Cooked. Even after many edits, replay only needs one
// immutable document revision, its resource resolver and its original sampling state.
#[derive(Clone)]
pub struct PreviewSource {
    package: Package,
    inputs: BTreeMap<String, Image>,
    overrides: BTreeMap<String, materialcraft_core::Value>,
    graph: usize,
    environment: EvaluationEnvironment,
    decoder: Arc<Decoder>,
    pub(crate) executor: Arc<dyn BlurExecutor>,
    cache: Weak<Mutex<Cache>>,
    generation: u64,
    sampling: Option<Arc<PreviewSampling>>,
}

impl std::fmt::Debug for PreviewSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreviewSource").field("graph", &self.graph).finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub(crate) struct EditorPreview {
    pub source: Arc<PreviewSource>,
    previous: Option<Arc<Cooked>>,
    reuse: BTreeSet<NodeId>,
    pub pinned: BTreeSet<NodeId>,
    pub candidates: BTreeMap<NodeId, f64>,
    pub budget: crate::preview_cache::Budget,
}

impl Options<'_> {
    pub fn disable_editor_preview(&mut self) {
        self.editor = None;
    }
    /// Enable selective retention for a native editor with an owned, replayable document.
    pub fn enable_editor_preview(
        &mut self,
        package: &Package,
        graph: usize,
        decoder: Arc<Decoder>,
        executor: Arc<dyn BlurExecutor>,
        cache: &Arc<Mutex<Cache>>,
        previous: Option<Cooked>,
        mut pinned: BTreeSet<NodeId>,
    ) {
        self.disable_editor_preview();
        let Some(document) = package.graphs.get(graph) else { return };
        // Nested graph options carry borrowed resources or device planes. Never
        // discard their full outputs unless the snapshot can replay them exactly.
        if self.parent_base.is_some()
            || self.parent_tiling.is_some()
            || self.parent_pixel_ratio.is_some()
            || !self.input_formats.is_empty()
            || !self.input_bases.is_empty()
            || !self.base_level_inputs.is_empty()
            || !self.device_inputs.is_empty()
            || !self.preview_input_keys.is_empty()
            || !self.bitmap_formats.is_empty()
            || !self.literal_inputs.is_empty()
            || self.registry.is_some()
            || self.resource_root.is_some()
            || self.resource_package.is_some()
            || !self.graph_stack.is_empty()
            || self.depth != 0
        {
            return;
        }
        if !self.keep_device_outputs || executor.retain_host_fallback() || self.max_size.is_some() || self.only.is_some() {
            return;
        }
        let (enabled, generation) = {
            let history = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (history.enabled(), history.generation)
        };
        let mut clean = BTreeSet::new();
        if enabled
            && let Some(old) = &previous
            && !old.cancelled
            && let Some(source) = &old.preview_source
            && source.graph == graph
            && source.environment == self.environment
            && source.overrides == self.overrides
            && source.inputs.len() == self.inputs.len()
            && source
                .inputs
                .iter()
                .all(|(name, old)| self.inputs.get(name).is_some_and(|new| old.backing().matches(new) && old.integer_sampling() == new.integer_sampling()))
            && source.generation == generation
            && source.cache.ptr_eq(&Arc::downgrade(cache))
            && Arc::ptr_eq(&source.executor, &executor)
            && old.nodes.values().all(|result| result.error.is_none() && !result.outputs.is_empty())
        {
            clean = crate::preview_delta::unchanged(&source.package, package, graph);
        }
        let index = materialcraft_core::GraphIndex::new(document);
        let mut readers = BTreeMap::<NodeId, BTreeSet<NodeId>>::new();
        let budget = crate::preview_cache::Budget::new(executor.as_ref(), document.parent_size_px(), enabled);
        let mut candidates = BTreeMap::<NodeId, f64>::new();
        for edge in &document.connections {
            readers.entry(edge.from).or_default().insert(edge.to);
        }
        let mut active = BTreeSet::new();
        for node in &document.nodes {
            let id = node.id;
            let fanout = readers.get(&id).map_or(0, BTreeSet::len);
            if node.def == "output" {
                pinned.insert(id);
            } else if fanout >= 2 || matches!(node.def.as_str(), "graph_instance" | "input_color" | "input_grayscale" | "bitmap") {
                // A branch with many readers remains useful across local edits.
                candidates.insert(id, 1.0 + (fanout as f64).ln_1p());
            }
            let incoming = index.incoming(id);
            if pinned.contains(&id) || (!clean.contains(&id) && incoming.iter().all(|e| clean.contains(&e.from))) {
                active.extend(incoming.iter().map(|e| e.from));
            }
        }
        // Give the current slider's inputs a head start, but never pin them.
        for id in active {
            *candidates.entry(id).or_insert(1.0) *= 8.0;
        }
        // Walk back from edits and newly selected ports, stopping at an unchanged
        // full image. Clean thumbnail-only branches need no execution until requested.
        let mut need = pinned.clone();
        let mut reuse = BTreeSet::new();
        for id in index.topo_order().into_iter().rev() {
            if clean.contains(&id)
                && let Some(result) = previous.as_ref().and_then(|c| c.nodes.get(&id))
                && (!need.contains(&id) || !result.outputs.iter().any(NodeOutput::is_thumbnail))
            {
                reuse.insert(id);
            } else {
                need.extend(index.incoming(id).iter().map(|edge| edge.from));
            }
        }
        let source = Arc::new(PreviewSource {
            package: package.clone(),
            inputs: self.inputs.clone(),
            overrides: self.overrides.clone(),
            graph,
            environment: self.environment,
            decoder,
            executor,
            cache: Arc::downgrade(cache),
            generation,
            // The desktop normally passes the previous result's sampling state.
            // A cook with no recorded samplers still distinguishes enabled from disabled.
            sampling: previous
                .as_ref()
                .and_then(|old| old.preview_sampling.clone().or_else(|| old.preview_source.as_ref()?.sampling.as_ref().map(|_| Arc::default()))),
        });
        self.editor = Some(Arc::new(EditorPreview { source, previous: previous.map(Arc::new), reuse, pinned, candidates, budget }));
    }

    /// PreviewCook supplies the history after editor setup. Bind the actual
    /// history to this cook only, preserving the distinction between disabled
    /// sampling and a first preview with an empty history.
    pub(crate) fn bind_preview_sampling(&mut self) {
        let Some(editor) = &mut self.editor else { return };
        let history = self.previous_sampling;
        let matches = match (editor.source.sampling.as_deref(), history) {
            (None, None) => true,
            (Some(old), Some(current)) => std::ptr::eq(old, current) || (old.is_empty() && current.is_empty()),
            _ => false,
        };
        if !matches {
            let editor = Arc::make_mut(editor);
            editor.reuse.clear();
            Arc::make_mut(&mut editor.source).sampling = history.map(|state| Arc::new(state.clone()));
        }
    }
}

impl EditorPreview {
    pub fn reused(&self, id: NodeId, sampling: &mut PreviewSampling) -> Option<NodeResult> {
        if !self.reuse.contains(&id) {
            return None;
        }
        let previous = self.previous.as_ref()?;
        let mut result = previous.nodes.get(&id)?.clone();
        if let Some(state) = &previous.preview_sampling {
            sampling.copy_node(id, state);
        }
        if result.outputs.iter().any(NodeOutput::is_thumbnail) {
            for port in Arc::make_mut(&mut result.outputs) {
                if let NodeOutput::Device(image) = port
                    && let Some(old) = image.plane.as_any().downcast_ref::<NodePicture>()
                {
                    *image = NodePicture { source: self.source.clone(), ..old.clone() }.image(image);
                }
            }
        }
        result.cached = true;
        result.gpu = None;
        result.ms = 0.0;
        Some(result)
    }
}

impl PreviewSource {
    pub(crate) fn compact(self: &Arc<Self>, id: NodeId, port: usize, result: &mut NodeResult) -> bool {
        let Some(output @ NodeOutput::Device(image)) = result.outputs.get(port) else { return false };
        if output.is_thumbnail() || image.plane.bytes() <= u64::from(NODE_FACE_SIDE).pow(2) * 4 {
            return false;
        }
        let Some(icon) = image.plane.compact_thumbnail(NODE_FACE_SIDE) else { return false };
        let picture = NodePicture { icon, source: self.clone(), id, port, key: result.key, mean: Arc::default() };
        let replacement = NodeOutput::Device(picture.image(image));
        Arc::make_mut(&mut result.outputs)[port] = replacement;
        true
    }
}

#[derive(Clone)]
struct NodePicture {
    icon: Arc<dyn MaterialPlane>,
    source: Arc<PreviewSource>,
    id: NodeId,
    port: usize,
    key: u64,
    mean: Arc<OnceLock<[f32; 4]>>,
}

impl NodePicture {
    fn image(self, original: &MaterialImage) -> Arc<MaterialImage> {
        Arc::new(MaterialImage::new(original.size, original.kind, original.format, Arc::new(self), || None))
    }
}

impl MaterialPlane for NodePicture {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn thumbnail(&self, side: u32) -> Option<Vec<u8>> {
        self.icon.thumbnail(side)
    }
    fn bytes(&self) -> u64 {
        self.icon.bytes()
    }
    fn download(&self) -> Option<Image> {
        let result = self.source.replay(vec![self.id], None);
        let node = result.nodes.get(&self.id)?;
        if node.key != self.key {
            return None;
        }
        result.image(self.id, self.port).cloned()
    }
}

impl NodeOutput {
    fn picture(&self) -> Option<&NodePicture> {
        let Self::Device(image) = self else { return None };
        image.plane.as_any().downcast_ref()
    }
    pub fn is_thumbnail(&self) -> bool {
        self.picture().is_some()
    }
    pub fn preview_mean(&self) -> Option<[f32; 4]> {
        self.picture()?.mean.get().copied()
    }
}

impl PreviewSource {
    fn replay(&self, roots: Vec<NodeId>, observer: Option<&crate::CookObserver<'_>>) -> Cooked {
        let cache = self.cache.upgrade().unwrap_or_else(|| Arc::new(Mutex::new(Cache::new(0))));
        let mut options = Options::new(self.decoder.as_ref());
        options.blur_executor = Some(self.executor.as_ref());
        options.keep_device_outputs = true;
        options.environment = self.environment;
        options.inputs.clone_from(&self.inputs);
        options.overrides.clone_from(&self.overrides);
        options.previous_sampling = self.sampling.as_deref();
        options.only = Some(roots);
        options.observer = observer;
        options.replay = true;
        crate::cook(&self.package, self.graph, &options, &cache)
    }
}

impl Cooked {
    /// Exact inspection is opt-in. Recover missing means together in one traversal,
    /// releasing each replayed plane as soon as its last consumer has run.
    pub fn prepare_preview_means(&self) {
        let Some(source) = &self.preview_source else { return };
        let missing: BTreeMap<_, _> = self
            .nodes
            .iter()
            .filter_map(|(&id, result)| {
                let picture = result.outputs.first()?.picture()?;
                picture.mean.get().is_none().then_some((id, picture))
            })
            .collect();
        if missing.is_empty() {
            return;
        }
        let finished = |id: NodeId, result: &NodeResult| {
            if let Some(picture) = missing.get(&id)
                && picture.key == result.key
                && let Some(image) = result.outputs.first().and_then(NodeOutput::as_image)
            {
                let _ = picture.mean.set(image.mean());
            }
        };
        let observer = crate::CookObserver { focus: None, previous_ms: Default::default(), finished: &finished };
        source.replay(missing.keys().copied().collect(), Some(&observer));
    }
}
