//! Normalized image filters. One session owns its pipelines and most recent host/device result.
mod blur_device;
mod blur_source;
mod blur_submission;
mod blur_windows;
mod buffer_plane;
mod distance_device;
mod filter_device_state;
mod filter_gpu;
mod function_device;
mod fx_map_device;
mod fx_map_float_plane;
mod fx_map_pipelines;
mod fx_map_resident;
mod fx_map_traversal_device;
pub(crate) mod material_device;
mod pixel_device;
mod preview_memory;
mod scratch_planes;
mod slot;
mod warp_device;
mod window_buffer;

use blur_device::BlurDevice;
use craft_texture::Image;
use filter_device_state::FilterDeviceState;
use filter_gpu::FilterGpu;
use function_device::FunctionDevice;
use materialcraft_core::OutputFormat;
use materialcraft_nodes::{
    atomic::{BlurAxis, BlurExecution, BlurExecutor, GrayFilter, MaterialInput, MaterialPass, MaterialPlane, WarpSampling},
    function::{GpuFunction, GpuFunctionOutput, PixelShader},
    pattern::{GpuRaster, GpuTraversal, TRAVERSAL_WORDS},
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

// Blur, warp and the FX-Map atlas read float channels even from packed host allocations
fn plane_bytes(image: &Image) -> usize {
    image.width() as usize * image.height() as usize * image.kind().channels() * size_of::<f32>()
}

fn upload_plane(device: &wgpu::Device, label: &'static str, image: &Image) -> Option<wgpu::Buffer> {
    use wgpu::BufferUsages as Usage;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: plane_bytes(image) as u64,
        usage: Usage::STORAGE | Usage::COPY_SRC,
        mapped_at_creation: true,
    });
    {
        let mut mapped = buffer.slice(..).get_mapped_range_mut().ok()?;
        let mut offset = 0;
        image.visit_float_samples(|samples| {
            let bytes = bytemuck::cast_slice(samples);
            let end = offset + bytes.len();
            mapped.slice(offset..end).copy_from_slice(bytes);
            offset = end;
        });
    }
    buffer.unmap();
    Some(buffer)
}

// Cap the base plane separately from device binding limits. A job also owns a mip chain,
// its output and a readback; an adjacent filter may have one previous output on device
const MAX_PLANE_BYTES: usize = 64 << 20;
// The cold crossover includes opening a compute device. A one-axis job amortizes that cost later
const COLD_PIXEL_PASSES: u64 = 2 * 2048 * 2048;
const WARM_PIXELS: u64 = 512 * 512;

pub(super) fn executor() -> Option<Arc<dyn BlurExecutor>> {
    new_executor(None)
}

pub fn presentation_executor(device: wgpu::Device, queue: wgpu::Queue, info: wgpu::AdapterInfo, health: crate::DeviceHealth) -> Option<Arc<dyn BlurExecutor>> {
    new_executor(Some(FilterGpu { device, queue, info, health }))
}

/// Builds resident display fixtures on the selected adapter, including software in hosted CI.
#[cfg(feature = "test-support")]
pub fn presentation_test_executor(device: wgpu::Device, queue: wgpu::Queue, info: wgpu::AdapterInfo, health: crate::DeviceHealth) -> Arc<dyn BlurExecutor> {
    Arc::new(NativeFilters::new(true, Some(FilterGpu { device, queue, info, health })))
}

fn new_executor(gpu: Option<FilterGpu>) -> Option<Arc<dyn BlurExecutor>> {
    let preference = std::env::var("MATERIALCRAFT_COMPUTE").unwrap_or_default();
    (preference != "cpu").then(|| {
        let force = preference == "gpu";

        // Presentation pipelines must stay on the queue that owns the viewport
        let filters = if gpu.is_some() {
            NativeFilters::new(force, gpu)
        } else {
            let pool = filter_device_state::DevicePool::for_mode(force);
            NativeFilters { force, device: pool.acquire(), pool: Some(pool), ..Default::default() }
        };
        Arc::new(filters) as _
    })
}

#[derive(Default)]
struct NativeFilters {
    #[cfg(test)]
    contention: Option<std::sync::mpsc::Sender<()>>,
    force: bool,
    device: Arc<slot::Slot>,
    pool: Option<&'static filter_device_state::DevicePool>,
    functions: Mutex<FunctionDevice>,
    memory: Arc<Mutex<preview_memory::PreviewMemory>>,
    gpu: Option<FilterGpu>,
}

impl BlurExecutor for NativeFilters {
    fn preview_memory(&self) -> Option<(u64, u64)> {
        let gpu = self.gpu.as_ref()?;
        preview_memory::PreviewMemory::sample(&self.memory, &gpu.info)
    }

    fn set_preview_storage_limit(&self, bytes: u64) {
        self.device.set_storage_limit(bytes.min(4 * MAX_PLANE_BYTES as u64));
    }

    fn preview_reserved_bytes(&self) -> Option<u64> {
        Some(self.gpu.as_ref()?.device.generate_allocator_report()?.total_reserved_bytes)
    }

    fn execute(&self, image: &Image, passes: &[BlurAxis], format: OutputFormat, cancel: Option<&AtomicBool>) -> Option<(Image, BlurExecution)> {
        let maximum = maximum_level(format)?;
        let (w, h) = (image.width(), image.height());
        if !image.integer_sampling()
            || !w.is_power_of_two()
            || !h.is_power_of_two()
            || w.max(h) > craft_texture::MAX_SIDE
            || plane_bytes(image) > MAX_PLANE_BYTES
            || passes.is_empty()
            || !passes.iter().all(|axis| axis.supports_normalized_window(if axis.horizontal { w } else { h }))
        {
            return None;
        }

        let pixels = u64::from(w) * u64::from(h);
        self.run(pixels, pixels * passes.len() as u64, false, false, cancel, |device, cancelled| device.filter(image, passes, maximum, cancelled))
    }

    fn directional_warp(&self, source: &Image, map: &Image, sampling: WarpSampling, cancel: Option<&AtomicBool>) -> Option<(Image, BlurExecution)> {
        maximum_level(sampling.destination)?;
        if !source.integer_sampling()
            || ![source, map].iter().all(|image| {
                image.is_gray()
                    && image.width().is_power_of_two()
                    && image.height().is_power_of_two()
                    && image.width().max(image.height()) <= craft_texture::MAX_SIDE
                    && plane_bytes(image) <= MAX_PLANE_BYTES
            })
            || !sampling.step.iter().all(|v| v.is_finite())
        {
            return None;
        }
        let pixels = u64::from(map.width()) * u64::from(map.height());
        // Four texture taps and a second input. Include both transfers when choosing the cold crossover.
        self.run(pixels, pixels * 2, true, false, cancel, |device, cancelled| {
            device.filters(&[source, map], &[GrayFilter::DirectionalWarp { source: 0, map: 1, sampling }], map, cancelled)
        })
    }

    fn pixel_processor(
        &self,
        shader: &PixelShader,
        size: [u32; 2],
        format: OutputFormat,
        cancel: Option<&AtomicBool>,
    ) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        let maximum = maximum_level(format)?;
        let pixels = u64::from(size[0]) * u64::from(size[1]);
        if !shader.grey || !shader.images.is_empty() || !size.iter().all(|side| side.is_power_of_two()) || pixels > (MAX_PLANE_BYTES / size_of::<f32>()) as u64
        {
            return None;
        }

        // Use the same admission policy as image filters
        self.run(pixels, pixels, false, false, cancel, |device, cancelled| device.pixel_processor(shader, size, maximum, cancelled))
    }

    fn retain_host_fallback(&self) -> bool {
        !self.force
    }

    fn require_fx_map_gpu(&self) -> bool {
        self.force
    }

    fn fx_map_resident(
        &self,
        job: &GpuTraversal<'_>,
        params: &materialcraft_nodes::pattern::ResidentQuadrants,
        format: OutputFormat,
        cancel: Option<&AtomicBool>,
    ) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        self.run(0, 0, false, true, cancel, |device, cancelled| device.resident_quadrants(job, params, fx_map_device::precision(format), cancelled))
    }

    fn fx_map_traversal(&self, job: &GpuTraversal<'_>, cancel: Option<&AtomicBool>) -> Option<(Vec<[u32; TRAVERSAL_WORDS]>, BlurExecution)> {
        // Traversal precedes the tile counts used to estimate raster work
        self.run(0, 0, false, true, cancel, |device, _| device.fx_map_traversal(job, cancel))
    }

    fn fx_map(&self, batch: &GpuRaster<'_>, format: OutputFormat, cancel: Option<&AtomicBool>) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        let maximum = fx_map_device::precision(format);
        let pixels = u64::from(batch.size[0]) * u64::from(batch.size[1]);

        // Tile coverage is a better dispatch estimate than output area for overlapping stamps
        let tiles = batch.size.map(|side| side.div_ceil(materialcraft_nodes::pattern::TILE_SIDE));
        let tile_count = (tiles[0] * tiles[1]) as usize;
        let visits = u64::from(*batch.tiles.get(tile_count)?).checked_sub(tile_count as u64 + 1)?;
        let samples = visits * u64::from(materialcraft_nodes::pattern::TILE_SIDE.pow(2));

        // Dense tiles amortize device setup across more stamp visits
        // Even tiny outputs can require many stamp visits
        self.run(samples.max(pixels), samples.saturating_mul(4).max(COLD_PIXEL_PASSES), false, true, cancel, |device, cancelled| {
            device.fx_map(batch, maximum, cancelled)
        })
    }

    fn material_pass(
        &self,
        pass: &MaterialPass,
        inputs: &[Option<MaterialInput<'_>>],
        size: [u32; 2],
        kind: craft_texture::Kind,
        destination: OutputFormat,
        cancel: Option<&AtomicBool>,
    ) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        let maximum = maximum_level(destination)?;
        let pixels = u64::from(size[0]) * u64::from(size[1]);
        let resident = inputs.iter().flatten().any(|input| matches!(input, MaterialInput::Device(_)));
        self.run(pixels, pixels * 2, false, resident, cancel, |device, cancelled| device.material(pass, inputs, size, kind, maximum, cancelled))
    }

    fn gpu_function(
        &self,
        shader: &GpuFunction,
        inputs: &[&dyn MaterialPlane],
        output: GpuFunctionOutput,
        cancel: Option<&AtomicBool>,
    ) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        let cancelled = || cancel.is_some_and(|flag| flag.load(Ordering::Relaxed));
        if cancelled() {
            return None;
        }

        if inputs.is_empty() {
            let pixels = match output {
                GpuFunctionOutput::Value => 1,
                GpuFunctionOutput::Image { size, .. } => u64::from(size[0]) * u64::from(size[1]),
            };
            return self.run(pixels, pixels, false, false, cancel, |device, cancelled| {
                self.functions.lock().ok()?.gpu_function(shader, inputs, output, Some(device), cancelled)
            });
        }

        // Resident functions can use the input queue while legacy filters wait for readback
        self.functions.lock().ok()?.gpu_function(shader, inputs, output, None, &cancelled)
    }

    fn gray_filters(&self, inputs: &[&Image], filters: &[GrayFilter], cancel: Option<&AtomicBool>) -> Option<(Image, BlurExecution)> {
        let grid = *inputs.first()?;
        if filters.len() < 2
            || !grid.width().is_power_of_two()
            || !grid.height().is_power_of_two()
            || grid.width().max(grid.height()) > craft_texture::MAX_SIDE
            || plane_bytes(grid) > MAX_PLANE_BYTES
            || !inputs.iter().all(|image| image.is_gray() && image.integer_sampling() && (image.width(), image.height()) == (grid.width(), grid.height()))
        {
            return None;
        }
        let pixels = u64::from(grid.width()) * u64::from(grid.height());
        self.run(pixels, pixels.saturating_mul(filters.len() as u64), true, false, cancel, |device, cancelled| device.filters(inputs, filters, grid, cancelled))
    }
}

// Packed grayscale inputs may end in a partial storage word
fn initialized_buffer(device: &wgpu::Device, label: &str, usage: wgpu::BufferUsages, bytes: &[u8]) -> Option<wgpu::Buffer> {
    let size = (bytes.len() as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: true });
    buffer.slice(..).get_mapped_range_mut().ok()?.slice(..bytes.len()).copy_from_slice(bytes);
    buffer.unmap();
    Some(buffer)
}

fn maximum_level(format: OutputFormat) -> Option<u32> {
    match format {
        OutputFormat::U8 => Some(255),
        OutputFormat::Inherit | OutputFormat::U16 => Some(65535),
        _ => None,
    }
}

impl NativeFilters {
    fn new(force: bool, gpu: Option<FilterGpu>) -> Self {
        let filters = Self { force, gpu, ..Default::default() };
        if filters.gpu.is_some() {
            let _ = filters.preview_memory();
        }
        filters
    }

    fn run<T>(
        &self,
        pixels: u64,
        cold_work: u64,
        warp: bool,
        resident: bool,
        cancel: Option<&AtomicBool>,
        submit: impl FnOnce(&mut BlurDevice, &dyn Fn() -> bool) -> Option<(T, BlurExecution)>,
    ) -> Option<(T, BlurExecution)> {
        let cancelled = || cancel.is_some_and(|flag| flag.load(Ordering::Relaxed));

        // Keep small producers on the open viewport queue for direct binding
        let prefer_device = self.force || resident || self.gpu.is_some();

        // Wait for shared scratch buffers to avoid switching to CPU during contention
        let slot = loop {
            if cancelled() {
                return None;
            }

            match self.device.state.try_lock() {
                Ok(slot) => break slot,
                Err(std::sync::TryLockError::WouldBlock) if prefer_device || pixels >= WARM_PIXELS => {
                    #[cfg(test)]
                    if let Some(signal) = &self.contention {
                        let _ = signal.send(());
                    }
                    if cancel.is_none() {
                        break self.device.state.lock().ok()?;
                    }

                    // Let a superseded branch leave while another submission waits on the GPU
                    const CANCEL_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(2);
                    std::thread::sleep(CANCEL_CHECK_INTERVAL);
                }
                Err(_) => return None,
            }
        };
        self.device.with_state(slot, |slot| {
            let too_small = if slot.cold() { cold_work < COLD_PIXEL_PASSES } else { pixels < WARM_PIXELS };
            if cancelled() || (!prefer_device && too_small) {
                return None;
            }

            if matches!(*slot, FilterDeviceState::Draining { .. }) {
                if !slot.reap() {
                    return None;
                }

                if let Some(pool) = self.pool {
                    pool.release();
                }
            }

            let (device, setup_ms) = slot.acquire(self.force, warp, self.gpu.as_ref())?;
            let mut result = device.drain_pending(&cancelled).and_then(|()| submit(device, &cancelled));
            if let Some(fault) = device.opened.health.fault() {
                log::warn!("Material filter compute failed: {fault}");

                // A new device gets fresh pipelines and no images from the lost device
                if let FilterDeviceState::Ready(device) = std::mem::take(slot) {
                    *slot = FilterDeviceState::Draining { device, retry: fault.is_lost() || fault.is_out_of_memory() };

                    // The editor can release its executor before the worker returns
                    // Retain a draining slot until a nonblocking poll confirms the queue is idle
                    if let Some(pool) = self.pool {
                        pool.retain(&self.device);
                    }
                }
                return None;
            }

            if let Some((_, stats)) = &mut result {
                stats.setup_ms = setup_ms;
            }
            result
        })
    }
}

#[cfg(test)]
mod tests;
