use std::time::{Duration, Instant};

/// A busy queue can delay a readback without losing the device. Keep deadlines local to
/// the caller, while still observing actual device loss and errors from the shared health flag.
pub(crate) fn wait(health: &crate::DeviceHealth, device: &wgpu::Device, index: wgpu::SubmissionIndex, timeout: Duration, cancelled: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    health.wait_with_check(device, index, || !cancelled() && start.elapsed() < timeout) && health.is_ok()
}

pub(crate) const COOK_WAIT: Duration = Duration::from_secs(60);
