use super::{Decoder, NODE_FACE_SIDE, NodePicture};
use crate::{Cache, Cooked, NodeOutput, NodeResult, Options, PreviewSampling};
use craft_texture::Image;
use materialcraft_core::{EvaluationEnvironment, NodeId, Package};
use materialcraft_nodes::atomic::BlurExecutor;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

/// Retain the immutable replay inputs without keeping earlier cooks alive.
#[derive(Clone)]
pub struct PreviewSource {
    pub(super) package: Package,
    pub(super) inputs: BTreeMap<String, Image>,
    pub(super) overrides: BTreeMap<String, materialcraft_core::Value>,
    pub(super) graph: usize,
    pub(super) environment: EvaluationEnvironment,
    pub(super) decoder: Arc<Decoder>,
    pub(crate) executor: Arc<dyn BlurExecutor>,
    pub(super) cache: Weak<Mutex<Cache>>,
    pub(super) generation: u64,
    pub(super) sampling: Option<Arc<PreviewSampling>>,
}

impl std::fmt::Debug for PreviewSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreviewSource").field("graph", &self.graph).finish_non_exhaustive()
    }
}

impl PreviewSource {
    pub(crate) fn compact(self: &Arc<Self>, id: NodeId, port: usize, result: &mut NodeResult) -> bool {
        let Some(output @ NodeOutput::Device(image)) = result.outputs.get(port) else { return false };
        if output.is_thumbnail() {
            return false;
        }

        // Small images also need a card so they cannot be reused outside the full-image budget
        let Some(icon) = image.plane.compact_thumbnail(NODE_FACE_SIDE) else { return false };
        let picture = NodePicture { icon, source: self.clone(), id, port, key: result.key, mean: Arc::default() };
        let replacement = NodeOutput::Device(picture.image(image));
        Arc::make_mut(&mut result.outputs)[port] = replacement;
        true
    }

    pub(super) fn replay(&self, roots: Vec<NodeId>, observer: Option<&crate::CookObserver<'_>>) -> Cooked {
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
