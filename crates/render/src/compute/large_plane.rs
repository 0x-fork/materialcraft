//! A larger binding limit permits a pass. Only a live memory check admits its allocations
use super::{blur_device::BlurDevice, preview_memory::PreviewMemory};

/// Ask for at most one full 8K plane of packed RGBA16, without lowering any existing requirement
pub fn request_material_limits(request: &mut wgpu::Limits, adapter: &wgpu::Adapter) {
    let info = adapter.get_info();
    if info.device_type != wgpu::DeviceType::DiscreteGpu || !PreviewMemory::supported(info.vendor) {
        return;
    }

    const COLOR_BYTES: u64 = 8192 * 8192 * size_of::<[u16; 4]>() as u64;
    let available = adapter.limits();
    let capacity = available.max_storage_buffer_binding_size.min(available.max_buffer_size).min(COLOR_BYTES);
    request.max_storage_buffer_binding_size = request.max_storage_buffer_binding_size.max(capacity);
    request.max_buffer_size = request.max_buffer_size.max(capacity);
}

/// Unbudgeted scratch, tables and uploads keep the original binding ceiling
pub(crate) fn ordinary_limit(limits: &wgpu::Limits) -> u64 {
    limits.max_buffer_size.min(limits.max_storage_buffer_binding_size).min(wgpu::Limits::default().max_storage_buffer_binding_size)
}

pub(crate) fn headroom(memory: Option<(u64, u64)>, reserved: Option<u64>) -> u64 {
    let (Some((total, free)), Some(reserved)) = (memory, reserved) else { return 0 };

    // Leave half the card for other work and at least two packed color planes for display and readback
    // Subtract current reservations even when the last driver sample already includes some of them
    const DISPLAY_AND_READBACK: u64 = 1 << 30;
    (total / 2).min(free.saturating_sub(DISPLAY_AND_READBACK)).saturating_sub(reserved)
}

impl BlurDevice {
    /// Called under the executor lock, immediately before allocating an oversized working set
    pub(super) fn admits_planes(&self, largest: u64, working_bytes: u64) -> bool {
        let limits = self.opened.device.limits();
        if largest > limits.max_buffer_size.min(limits.max_storage_buffer_binding_size) {
            return false;
        }

        if largest <= ordinary_limit(&limits) {
            return true;
        }

        let memory = self.preview_memory.as_ref().and_then(|shared| PreviewMemory::sample(shared, &self.opened.info));
        let reserved = self.opened.device.generate_allocator_report().map(|report| report.total_reserved_bytes);
        working_bytes.max(largest) <= headroom(memory, reserved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_job_needs_both_current_free_memory_and_allocator_headroom() {
        const GIB: u64 = 1 << 30;
        let idle = Some((8 * GIB, 7 * GIB));
        let job = GIB;
        let allocated = Some(GIB);

        assert!(headroom(idle, allocated) >= job);
        assert!(headroom(None, allocated) < job);
        assert!(headroom(idle, None) < job);
        assert!(headroom(Some((8 * GIB, 2 * GIB)), allocated) < job);
        assert!(headroom(idle, Some(6 * GIB)) < job);
        assert!(headroom(Some((GIB, 0)), Some(GIB)) < job);
    }
}
