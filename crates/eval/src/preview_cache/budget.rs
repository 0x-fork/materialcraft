use materialcraft_nodes::atomic::BlurExecutor;

pub(super) const MIB: u64 = 1 << 20;
pub(super) const GIB: u64 = 1024 * MIB;

pub(super) fn allowance(total: u64, free: u64, size: [u32; 2]) -> u64 {
    const UI_RESERVE: u64 = 768 * MIB;
    const WORKING_BYTES_PER_PIXEL: u64 = 4 * 4 * size_of::<f32>() as u64;
    const BASE_RESERVE: u64 = 3 * GIB;
    const TOTAL_DIVISOR: u64 = 5;
    const FREE_DIVISOR: u64 = 3;

    // Reserve four RGBA32 images before admitting optional results
    let pixels = u64::from(size[0]) * u64::from(size[1]);
    let reserve = UI_RESERVE.saturating_add(pixels.saturating_mul(WORKING_BYTES_PER_PIXEL));
    let headroom = free.min(total).saturating_sub(reserve);
    (total.saturating_sub(BASE_RESERVE) / TOTAL_DIVISOR).min(headroom / FREE_DIVISOR)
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

            // Assume a small adapter and reserve 1 GiB for other users
            None => {
                const ASSUMED_TOTAL: u64 = 4 * GIB;
                const UNKNOWN_MEMORY_LIMIT: u64 = 128 * MIB;
                let reserved = executor.preview_reserved_bytes().unwrap_or(GIB);
                allowance(ASSUMED_TOTAL, (ASSUMED_TOTAL - GIB).saturating_sub(reserved), size).min(UNKNOWN_MEMORY_LIMIT)
            }
        }
        .min(ceiling);
        executor.set_preview_storage_limit(initial / 8);
        Self { initial, ceiling, size }
    }

    pub(super) fn current(&self, executor: &dyn BlurExecutor) -> u64 {
        // The asynchronous first reading can arrive during a long cook
        executor.preview_memory().map_or(self.initial, |(total, free)| allowance(total, free, self.size).min(self.ceiling))
    }
}
