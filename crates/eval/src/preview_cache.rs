//! Optional editor images compete for a byte budget. Required images, transient
//! kernel inputs and the small node cards are outside this budget.
use crate::{Cooked, NodeOutput, NodeResult, PreviewSource, cook_reuse::CookReuse, editor_preview::EditorPreview};
use materialcraft_core::NodeId;
use materialcraft_nodes::atomic::BlurExecutor;
use std::{collections::BTreeMap, sync::Arc};

const MIB: u64 = 1 << 20;
const GIB: u64 = 1024 * MIB;

fn allowance(total: u64, free: u64, size: [u32; 2]) -> u64 {
    // Leave space for the UI, the next material and four RGBA32 working images.
    // Spend at most one third of remaining headroom on optional results.
    let pixels = u64::from(size[0]) * u64::from(size[1]);
    let reserve = (768 * MIB).saturating_add(pixels.saturating_mul(64));
    let headroom = free.min(total).saturating_sub(reserve);
    (total.saturating_sub(3 * GIB) / 5).min(headroom / 3)
}

#[derive(Clone)]
pub(crate) struct Budget {
    initial: u64,
    ceiling: u64,
    size: [u32; 2],
}

impl Budget {
    pub fn new(executor: &dyn BlurExecutor, size: [u32; 2], enabled: bool) -> Self {
        let ceiling = if enabled {
            std::env::var("MATERIALCRAFT_GPU_CACHE_MIB").ok().and_then(|v| v.parse::<u64>().ok()).map_or(u64::MAX, |mib| mib.saturating_mul(MIB))
        } else {
            0
        };
        let initial = match executor.preview_memory() {
            Some((total, free)) => allowance(total, free, size),
            // Without a driver reading assume a small adapter and leave 1 GiB
            // for other users. Include the device allocator's unused reservation.
            None => {
                let reserved = executor.preview_reserved_bytes().unwrap_or(GIB);
                allowance(4 * GIB, (3 * GIB).saturating_sub(reserved), size).min(128 * MIB)
            }
        }
        .min(ceiling);
        executor.set_preview_storage_limit(initial / 8);
        Self { initial, ceiling, size }
    }

    fn current(&self, executor: &dyn BlurExecutor) -> u64 {
        // The asynchronous first reading can arrive during a long cook.
        executor.preview_memory().map_or(self.initial, |(total, free)| allowance(total, free, self.size).min(self.ceiling))
    }
}

#[derive(Clone, Debug)]
struct Entry {
    owners: Vec<(NodeId, usize)>,
    bytes: u64,
    score: f64,
    compaction_failed: bool,
}

/// Ranking of the optional full-size planes in one published preview.
/// No strong buffer references: a dropped result can be recycled immediately.
#[derive(Clone, Debug, Default)]
pub struct PreviewCache {
    budget: u64,
    bytes: u64,
    planes: BTreeMap<usize, Entry>,
    required: std::collections::BTreeSet<usize>,
}

impl PreviewCache {
    pub fn budget(&self) -> u64 {
        self.budget
    }
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
    pub fn len(&self) -> usize {
        self.planes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.planes.is_empty()
    }

    fn admit(&mut self, plane: usize, bytes: u64, benefit: f64, owner: (NodeId, usize)) {
        let entry = self.planes.entry(plane).or_insert_with(|| {
            self.bytes = self.bytes.saturating_add(bytes);
            Entry { owners: Vec::new(), bytes, score: 0.0, compaction_failed: false }
        });
        entry.owners.push(owner);
        entry.score = entry.score.max(benefit / bytes.max(1) as f64);
    }

    fn remove(&mut self, plane: usize) -> Option<Entry> {
        let entry = self.planes.remove(&plane)?;
        self.bytes = self.bytes.saturating_sub(entry.bytes);
        Some(entry)
    }

    fn victim(&self) -> Option<usize> {
        self.planes
            .iter()
            .filter(|(_, entry)| !entry.compaction_failed)
            .min_by(|(_, a), (_, b)| a.score.total_cmp(&b.score).then_with(|| a.owners.cmp(&b.owners)))
            .map(|(&key, _)| key)
    }

    fn trim(&mut self, nodes: &mut BTreeMap<NodeId, NodeResult>, source: &Arc<PreviewSource>, reuse: Option<&CookReuse>) {
        while self.bytes > self.budget {
            let Some(plane) = self.victim() else { break };
            let Some(entry) = self.planes.get_mut(&plane) else { break };
            entry.owners.retain(|&(id, port)| {
                let Some(result) = nodes.get_mut(&id) else { return false };
                if !source.compact(id, port, result) {
                    return true;
                }
                if let Some(reuse) = reuse {
                    reuse.release(result.key);
                }
                false
            });
            if entry.owners.is_empty() {
                self.remove(plane);
            } else {
                // A failed owner still holds the whole allocation. Skip it
                // for this cook so other, reclaimable victims get a turn.
                entry.compaction_failed = true;
            }
        }
    }

    pub(crate) fn retire(cooked: &mut Cooked, editor: &EditorPreview, id: NodeId, cost: f64, reuse: &CookReuse) {
        let Some(result) = cooked.nodes.get_mut(&id) else { return };
        let cache = &mut cooked.preview_cache;
        let budget = editor.budget.current(editor.source.executor.as_ref());
        if cache.budget != budget {
            cache.budget = budget;
            editor.source.executor.set_preview_storage_limit(budget / 8);
        }
        for port in 0..result.outputs.len() {
            let output = &result.outputs[port];
            let NodeOutput::Device(image) = output else { continue };
            if output.is_thumbnail() {
                continue;
            }
            let plane = Arc::as_ptr(&image.plane).cast::<()>() as usize;
            if editor.pinned.contains(&id) {
                // A material output can alias its producer at no extra cost.
                cache.required.insert(plane);
                cache.remove(plane);
                continue;
            }
            if cache.required.contains(&plane) {
                continue;
            }
            let bytes = image.plane.bytes();
            if let Some(weight) = editor.candidates.get(&id)
                && bytes <= cache.budget
                && bytes > 0
            {
                cache.admit(plane, bytes, cost * weight, (id, port));
            } else if editor.source.compact(id, port, result) {
                reuse.release(result.key);
            } else {
                cache.admit(plane, bytes, 0.0, (id, port));
                if let Some(entry) = cache.planes.get_mut(&plane) {
                    entry.compaction_failed = true;
                }
            }
        }
        cache.trim(&mut cooked.nodes, &editor.source, Some(reuse));
    }
}

impl Cooked {
    /// Reclaim expendable planes before cloning an old preview for another
    /// cook. Never wait for a driver query or re-evaluate the graph here.
    pub fn trim_preview_cache(&mut self) {
        let Some(source) = &self.preview_source else { return };
        if self.preview_cache.is_empty() {
            return;
        }
        let Some((total, free)) = source.executor.preview_memory() else { return };
        let Some(size) = self.parent_size else { return };
        let budget = allowance(total, free, size);
        if budget < self.preview_cache.budget || self.preview_cache.bytes > self.preview_cache.budget {
            let budget = budget.min(self.preview_cache.budget);
            for entry in self.preview_cache.planes.values_mut() {
                entry.compaction_failed = false;
            }
            source.executor.set_preview_storage_limit(budget / 8);
            self.preview_cache.budget = budget;
            self.preview_cache.trim(&mut self.nodes, source, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headroom_controls_optional_retention_even_on_large_adapters() {
        let normal = allowance(4 * GIB, 3 * GIB, [2048; 2]);
        assert!(normal > 0);
        assert!(normal < allowance(16 * GIB, 10 * GIB, [2048; 2]));
        assert!(normal > allowance(4 * GIB, 1200 * MIB, [2048; 2]));
        assert_eq!(allowance(32 * GIB, 512 * MIB, [2048; 2]), 0);
        assert!(allowance(8 * GIB, 2 * GIB, [1024; 2]) > allowance(8 * GIB, 2 * GIB, [4096; 2]));
    }

    #[test]
    fn higher_rebuild_cost_per_byte_survives_and_aliases_count_once() {
        let mut cache = PreviewCache::default();
        cache.admit(1, 64, 10.0, (NodeId(1), 0));
        cache.admit(2, 256, 20.0, (NodeId(2), 0));
        assert_eq!(cache.victim(), Some(2));
        let before = cache.bytes();
        cache.admit(2, 256, 80.0, (NodeId(3), 0));
        assert_eq!(cache.bytes(), before);
        assert_eq!(cache.victim(), Some(1));
    }
}
