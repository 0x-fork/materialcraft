use super::blur_device::{BlurDevice, WORKGROUP_SIDE};
use super::distance_device::DistanceDevice;
use craft_gpu_device::DeviceHealth;
use craft_texture::{Image, ImageBacking, Kind, Limits, StoredSamples};
use materialcraft_nodes::{
    atomic::{BlurExecution, MaterialInput, MaterialPass, MaterialPlane},
    function::GpuFunctionBinding,
};
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use wgpu::{BufferUsages as Usage, util::DeviceExt};

const GRAY_FLOAT: u32 = 1;
const RGBA_FLOAT: u32 = 2;
const RGBA_WORDS: u32 = 3;
const RGBA_BYTES: u32 = 4;
const GRAY_WORDS: u32 = 5;
const GRAY_BYTES: u32 = 6;

// Each storage word carries four bytes or two short codes in sample order
fn material_samples(image: &Image) -> (u32, &[u8]) {
    let gray = image.is_gray();
    match image.stored_samples() {
        StoredSamples::U8(codes) => (if gray { GRAY_BYTES } else { RGBA_BYTES }, codes),
        StoredSamples::U16(codes) => (if gray { GRAY_WORDS } else { RGBA_WORDS }, bytemuck::cast_slice(codes)),
        _ => (if gray { GRAY_FLOAT } else { RGBA_FLOAT }, bytemuck::cast_slice(image.data())),
    }
}

pub(super) struct MaterialDevice {
    module: wgpu::ShaderModule,
    distance: OnceLock<DistanceDevice>,
    pipeline: wgpu::ComputePipeline,
    empty: wgpu::Buffer,
    uploads: Vec<(ImageBacking, wgpu::Buffer)>,
    reciprocal: wgpu::Buffer,
}

pub(super) struct BufferPlane {
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) health: DeviceHealth,
    pub(super) normalized: wgpu::Buffer,
    pub(super) buffer: wgpu::Buffer,
    size: [u32; 2],
    kind: Kind,
    thumbnail: Arc<OnceLock<wgpu::ComputePipeline>>,
    histogram: Arc<OnceLock<wgpu::ComputePipeline>>,
}

/// The storage plane for a viewport using the very same wgpu device.
pub(crate) fn resident_plane<'a>(image: &'a materialcraft_nodes::atomic::MaterialImage, device: &wgpu::Device) -> Option<(&'a wgpu::Buffer, u32)> {
    let float = image.plane.as_any().downcast_ref::<super::fx_map_float_plane::FxMapFloatPlane>();
    let plane = float.map_or(&image.plane, |fx| &fx.stored).as_any().downcast_ref::<BufferPlane>()?;
    let layout = plane.display_layout(float.is_some());
    (&plane.device == device && plane.health.is_ok() && image.size == plane.size && image.kind == plane.kind).then_some((&plane.buffer, layout))
}

/// A gray plane holding exactly `values` on `device`, for tests that need stored floats no pass would write (NaN)
#[cfg(test)]
pub(crate) fn gray_plane(device: &wgpu::Device, queue: &wgpu::Queue, health: DeviceHealth, size: [u32; 2], values: &[f32]) -> Arc<dyn MaterialPlane> {
    test_plane(device, queue, health, size, Kind::Gray, values)
}

#[cfg(test)]
pub(super) fn test_plane(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    health: DeviceHealth,
    size: [u32; 2],
    kind: Kind,
    values: &[f32],
) -> Arc<dyn MaterialPlane> {
    let stored = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Test plane"),
        contents: bytemuck::cast_slice(values),
        usage: Usage::STORAGE | Usage::COPY_SRC,
    });
    Arc::new(BufferPlane {
        buffer: stored,
        normalized: buffer(device, "Test normalized", 4, Usage::STORAGE),
        size,
        kind,
        device: device.clone(),
        queue: queue.clone(),
        health,
        thumbnail: Arc::default(),
        histogram: Arc::default(),
    })
}

struct ValueBuffer(BufferPlane);

/// Packed RGBA8 is only suitable for display. Keep it separate from shader inputs.
struct ThumbnailPlane {
    device: wgpu::Device,
    queue: wgpu::Queue,
    health: DeviceHealth,
    pixels: wgpu::Buffer,
    side: u32,
}

impl MaterialPlane for ThumbnailPlane {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn bytes(&self) -> u64 {
        self.pixels.size()
    }

    fn download(&self) -> Option<Image> {
        None
    }

    fn thumbnail(&self, side: u32) -> Option<Vec<u8>> {
        if side != self.side || self.health.fault().is_some() {
            return None;
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let readback = buffer(&self.device, "Thumbnail readback", self.bytes(), Usage::COPY_DST | Usage::MAP_READ);
        encoder.copy_buffer_to_buffer(&self.pixels, 0, &readback, 0, self.bytes());
        map_readback(&self.device, &self.queue, &self.health, encoder, &readback, || false, |bytes| Some(bytes.to_vec()))
    }
}

impl MaterialPlane for ValueBuffer {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn bytes(&self) -> u64 {
        self.0.bytes()
    }

    fn download(&self) -> Option<Image> {
        None
    }

    fn read_value(&self) -> Option<[f32; 4]> {
        self.0.read(self.0.device.create_command_encoder(&Default::default()), &self.0.buffer, |mapped| {
            bytemuck::try_from_bytes::<[f32; 4]>(mapped).ok().copied()
        })
    }
}

/// Buffer storage and encoding must match the generated function's binding.
pub(super) fn function_plane<'a>(plane: &'a dyn MaterialPlane, binding: &GpuFunctionBinding) -> Option<&'a BufferPlane> {
    match binding {
        GpuFunctionBinding::Image(_) => plane.as_any().downcast_ref::<BufferPlane>(),
        GpuFunctionBinding::Value(_) => plane.as_any().downcast_ref::<ValueBuffer>().map(|value| &value.0),
    }
}

impl MaterialPlane for BufferPlane {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn bytes(&self) -> u64 {
        self.buffer.size()
    }

    fn download(&self) -> Option<Image> {
        let encoder = self.device.create_command_encoder(&Default::default());
        let [w, h] = self.size;
        self.read(encoder, &self.buffer, |mapped| {
            let image = match self.kind {
                Kind::Gray => Image::from_data(w, h, self.kind, bytemuck::try_cast_slice::<_, f32>(mapped).ok()?.to_vec(), &Limits::default()),
                Kind::Color => Image::from_unorm16(w, h, self.kind, bytemuck::try_cast_slice::<_, u16>(mapped).ok()?.to_vec(), &Limits::default()),
            };
            image.ok().map(|image| image.with_integer_sampling(true))
        })
    }

    fn read_texels(&self, texels: &[[u32; 2]], pixels: &mut [[f32; 4]], cancel: Option<&AtomicBool>) -> Option<u64> {
        self.read_texels_with_layout(false, texels, pixels, cancel)
    }

    fn histogram(&self) -> Option<Vec<[u32; 256]>> {
        if self.health.fault().is_some() {
            return None;
        }
        let device = &self.device;
        let pipeline = self.histogram.get_or_init(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Levels histogram"),
                source: wgpu::ShaderSource::Wgsl(include_str!("material_histogram.wgsl").into()),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Levels histogram"),
                layout: None,
                module: &module,
                entry_point: Some("histogram"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let size = self.size.map(|side| side.min(256));
        let channels = if self.kind == Kind::Gray { 1_u32 } else { 3 };
        let settings = [[self.size[0], self.size[1], size[0], size[1]], [channels, 0, 0, 0]];
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Levels histogram settings"),
            contents: bytemuck::bytes_of(&settings),
            usage: Usage::UNIFORM,
        });
        let output = buffer(device, "Levels histogram bins", u64::from(channels) * 1024, Usage::STORAGE | Usage::COPY_SRC);
        let buffers = [&params, &self.buffer, &output];
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Levels histogram buffers"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &std::array::from_fn::<_, 3, _>(|index| wgpu::BindGroupEntry { binding: index as u32, resource: buffers[index].as_entire_binding() }),
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut compute = encoder.begin_compute_pass(&Default::default());
            compute.set_pipeline(pipeline);
            compute.set_bind_group(0, &bindings, &[]);
            compute.dispatch_workgroups(size[0].div_ceil(WORKGROUP_SIDE), size[1].div_ceil(WORKGROUP_SIDE), 1);
        }
        self.read(encoder, &output, |bytes| Some(bytemuck::try_cast_slice::<_, [u32; 256]>(bytes).ok()?.to_vec()))
    }

    fn thumbnail(&self, side: u32) -> Option<Vec<u8>> {
        self.thumbnail_bytes(side, false)
    }

    fn compact_thumbnail(&self, side: u32) -> Option<Arc<dyn MaterialPlane>> {
        self.thumbnail_plane(side, false)
    }
}

impl BufferPlane {
    // Shared layout codes for thumbnails and both viewport shaders
    fn display_layout(&self, float_color: bool) -> u32 {
        match self.kind {
            Kind::Gray => 0,
            Kind::Color if float_color => 2,
            Kind::Color => 1,
        }
    }

    pub(super) fn read_texels_with_layout(&self, float_color: bool, texels: &[[u32; 2]], pixels: &mut [[f32; 4]], cancel: Option<&AtomicBool>) -> Option<u64> {
        if self.health.fault().is_some()
            || texels.is_empty()
            || texels.len() != pixels.len()
            || texels.iter().any(|&[x, y]| x >= self.size[0] || y >= self.size[1])
        {
            return None;
        }
        let stride = if self.kind == Kind::Gray {
            4
        } else if float_color {
            16
        } else {
            8
        };
        let bytes = texels.len() as u64 * stride;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let readback = buffer(&self.device, "Material texel readback", bytes, Usage::COPY_DST | Usage::MAP_READ);
        for (index, &[x, y]) in texels.iter().enumerate() {
            let offset = (u64::from(y) * u64::from(self.size[0]) + u64::from(x)) * stride;
            encoder.copy_buffer_to_buffer(&self.buffer, offset, &readback, index as u64 * stride, stride);
        }
        self.map_readback(encoder, &readback, cancel, |mapped| {
            match self.kind {
                Kind::Gray => {
                    let samples = bytemuck::try_cast_slice::<_, f32>(mapped).ok()?;
                    for (pixel, &gray) in pixels.iter_mut().zip(samples) {
                        *pixel = [gray, gray, gray, 1.0];
                    }
                }
                Kind::Color if float_color => {
                    pixels.copy_from_slice(bytemuck::try_cast_slice::<_, [f32; 4]>(mapped).ok()?);
                }
                Kind::Color => {
                    let samples = bytemuck::try_cast_slice::<_, [u16; 4]>(mapped).ok()?;
                    for (pixel, &codes) in pixels.iter_mut().zip(samples) {
                        *pixel = codes.map(|code| f32::from(code) / f32::from(u16::MAX));
                    }
                }
            }
            Some(bytes)
        })
    }

    pub(super) fn float_thumbnail(&self, side: u32) -> Option<Vec<u8>> {
        self.thumbnail_bytes(side, true)
    }

    pub(super) fn compact_float_thumbnail(&self, side: u32) -> Option<Arc<dyn MaterialPlane>> {
        self.thumbnail_plane(side, true)
    }

    fn thumbnail_bytes(&self, side: u32, float_color: bool) -> Option<Vec<u8>> {
        let (encoder, output) = self.encode_thumbnail(side, float_color)?;
        self.read(encoder, &output, |bytes| Some(bytes.to_vec()))
    }

    fn thumbnail_plane(&self, side: u32, float_color: bool) -> Option<Arc<dyn MaterialPlane>> {
        let (encoder, pixels) = self.encode_thumbnail(side, float_color)?;
        self.queue.submit([encoder.finish()]);
        Some(Arc::new(ThumbnailPlane { device: self.device.clone(), queue: self.queue.clone(), health: self.health.clone(), pixels, side }))
    }

    fn encode_thumbnail(&self, side: u32, float_color: bool) -> Option<(wgpu::CommandEncoder, wgpu::Buffer)> {
        let [width, height] = self.size.map(|length| length.min(side));
        let groups = [width, height].map(|length| length.div_ceil(WORKGROUP_SIDE));
        let bytes = u64::from(width) * u64::from(height) * 4;
        let device = &self.device;
        let limits = device.limits();
        if side == 0
            || bytes > limits.max_buffer_size.min(limits.max_storage_buffer_binding_size)
            || groups[0].max(groups[1]) > limits.max_compute_workgroups_per_dimension
            || self.health.fault().is_some()
        {
            return None;
        }
        let pipeline = self.thumbnail.get_or_init(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Material thumbnail"),
                source: wgpu::ShaderSource::Wgsl(include_str!("material_thumbnail.wgsl").into()),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Material thumbnail"),
                layout: None,
                module: &module,
                entry_point: Some("thumbnail"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let settings = [self.size[0], self.size[1], side, self.display_layout(float_color)];
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Material thumbnail settings"),
            contents: bytemuck::cast_slice(&settings),
            usage: Usage::UNIFORM,
        });
        let output = buffer(device, "Material thumbnail pixels", bytes, Usage::STORAGE | Usage::COPY_SRC);
        let buffers = [&params, &self.buffer, &output];
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Material thumbnail inputs"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &std::array::from_fn::<_, 3, _>(|slot| wgpu::BindGroupEntry { binding: slot as u32, resource: buffers[slot].as_entire_binding() }),
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut compute = encoder.begin_compute_pass(&Default::default());
            compute.set_pipeline(pipeline);
            compute.set_bind_group(0, &binding, &[]);
            compute.dispatch_workgroups(groups[0], groups[1], 1);
        }
        Some((encoder, output))
    }

    pub(super) fn function_output(&self, buffer: wgpu::Buffer, size: [u32; 2], kind: Option<Kind>) -> Arc<dyn MaterialPlane> {
        let plane = BufferPlane {
            buffer,
            normalized: self.normalized.clone(),
            size,
            kind: kind.unwrap_or(Kind::Color),
            device: self.device.clone(),
            queue: self.queue.clone(),
            health: self.health.clone(),
            thumbnail: Arc::clone(&self.thumbnail),
            histogram: Arc::clone(&self.histogram),
        };
        match kind {
            Some(_) => Arc::new(plane),
            None => Arc::new(ValueBuffer(plane)),
        }
    }

    pub(super) fn read<T>(&self, mut encoder: wgpu::CommandEncoder, source: &wgpu::Buffer, decode: impl FnOnce(&[u8]) -> Option<T>) -> Option<T> {
        if self.health.fault().is_some() {
            return None;
        }
        let readback = buffer(&self.device, "Material readback", source.size(), Usage::COPY_DST | Usage::MAP_READ);
        encoder.copy_buffer_to_buffer(source, 0, &readback, 0, source.size());
        self.map_readback(encoder, &readback, None, decode)
    }

    fn map_readback<T>(
        &self,
        encoder: wgpu::CommandEncoder,
        readback: &wgpu::Buffer,
        cancel: Option<&AtomicBool>,
        decode: impl FnOnce(&[u8]) -> Option<T>,
    ) -> Option<T> {
        map_readback(&self.device, &self.queue, &self.health, encoder, readback, || cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)), decode)
    }
}

pub(super) fn map_readback<T>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    health: &DeviceHealth,
    encoder: wgpu::CommandEncoder,
    readback: &wgpu::Buffer,
    cancelled: impl Fn() -> bool,
    decode: impl FnOnce(&[u8]) -> Option<T>,
) -> Option<T> {
    if cancelled() || health.fault().is_some() {
        return None;
    }
    let submission = queue.submit([encoder.finish()]);
    read_submitted(device, health, submission, readback, cancelled, decode)
}

pub(super) fn read_submitted<T>(
    device: &wgpu::Device,
    health: &DeviceHealth,
    submission: wgpu::SubmissionIndex,
    readback: &wgpu::Buffer,
    cancelled: impl Fn() -> bool,
    decode: impl FnOnce(&[u8]) -> Option<T>,
) -> Option<T> {
    crate::gpu_wait::map_read(health, device, submission, readback, crate::gpu_wait::COOK_WAIT, cancelled)?;
    let mapped = readback.slice(..).get_mapped_range().ok()?;
    let result = decode(&mapped);
    drop(mapped);
    readback.unmap();
    result
}

impl MaterialDevice {
    pub(super) fn trim_uploads(&mut self, limit: u64) -> u64 {
        let mut bytes = self.uploads.iter().map(|(_, buffer)| buffer.size()).sum::<u64>();
        while bytes > limit {
            bytes -= self.uploads.remove(0).1.size();
        }
        limit - bytes
    }

    fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Material blend, gradient and normal"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("material.wgsl"),
                    include_str!("text.wgsl"),
                    include_str!("material_adjust.wgsl"),
                    include_str!("distance.wgsl"),
                    include_str!("normalized_address.wgsl"),
                    include_str!("normalized.wgsl")
                )
                .into(),
            ),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Material blend, gradient and normal"),
            layout: None,
            module: &module,
            entry_point: Some("material"),
            compilation_options: Default::default(),
            cache: None,
        });
        // A fourth lane gives each coefficient triple the array stride required by WGSL uniforms
        let coefficients = materialcraft_nodes::function::gpu_reciprocal_coefficients().map(|[a, b, c]| [a, b, c, 0]);
        let reciprocal = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Material reciprocal coefficients"),
            contents: bytemuck::bytes_of(&coefficients),
            usage: Usage::UNIFORM,
        });
        Self {
            module,
            distance: OnceLock::new(),
            pipeline,
            empty: buffer(device, "Unused material input", 16, Usage::STORAGE),
            uploads: Vec::new(),
            reciprocal,
        }
    }

    fn input(&mut self, device: &wgpu::Device, input: MaterialInput<'_>, previous: Option<wgpu::Buffer>, uploaded: &mut u64) -> Option<(u32, wgpu::Buffer)> {
        let host = match input {
            MaterialInput::Device(image) => {
                if let Some(resident) = image.plane.as_any().downcast_ref::<BufferPlane>().filter(|plane| &plane.device == device) {
                    let encoding = if resident.kind == Kind::Gray { GRAY_FLOAT } else { RGBA_WORDS };
                    return Some((encoding, resident.buffer.clone()));
                }
                image.host()?
            }
            MaterialInput::Host(host) => host,
        };
        if !host.integer_sampling() || !host.is_portable_unorm() {
            return None;
        }

        // Legacy blur and warp slots always contain floats, even for packed host images
        if let Some(live) = previous {
            return Some((if host.is_gray() { GRAY_FLOAT } else { RGBA_FLOAT }, live));
        }

        let (encoding, samples) = material_samples(host);
        if let Some((_, live)) = self.uploads.iter().rev().find(|(backing, _)| backing.matches(host)) {
            return Some((encoding, live.clone()));
        }

        let limit = device.limits().max_buffer_size.min(device.limits().max_storage_buffer_binding_size);
        // Include the final storage word in the device limit and upload budget
        let bytes = (samples.len() as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        if bytes > limit {
            return None;
        }
        let buffer = super::initialized_buffer(device, "Material input", Usage::STORAGE, samples)?;
        *uploaded += bytes;
        // Reuse recent host boundaries without growing the device working set with the document.
        const CACHE_BYTES: u64 = 4 * super::MAX_PLANE_BYTES as u64;
        if bytes <= CACHE_BYTES {
            self.trim_uploads(CACHE_BYTES - bytes);
            self.uploads.push((host.backing(), buffer.clone()));
        }
        Some((encoding, buffer))
    }
}

fn buffer(device: &wgpu::Device, label: &'static str, size: u64, usage: Usage) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
}

impl BlurDevice {
    pub(super) fn device_plane(&self, buffer: wgpu::Buffer, size: [u32; 2], kind: Kind) -> Arc<dyn MaterialPlane> {
        Arc::new(BufferPlane {
            buffer,
            normalized: self.normalized.clone(),
            size,
            kind,
            device: self.opened.device.clone(),
            queue: self.opened.queue.clone(),
            health: self.opened.health.clone(),
            thumbnail: Arc::clone(&self.material_thumbnail),
            histogram: Arc::clone(&self.material_histogram),
        })
    }

    pub(super) fn material(
        &mut self,
        pass: &MaterialPass,
        inputs: &[Option<MaterialInput<'_>>],
        size: [u32; 2],
        kind: Kind,
        maximum: u32,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        let start = Instant::now();
        let blur = match pass {
            MaterialPass::Blur { passes } => Some((passes.as_slice(), None)),
            MaterialPass::AxisBlur { axis } => Some((std::slice::from_ref(axis), None)),
            MaterialPass::ShearedBlur { axis, uv_slope } => Some((std::slice::from_ref(axis), Some(*uv_slope))),
            _ => None,
        };
        if let Some((passes, uv_slope)) = blur {
            let input = inputs.first().copied().flatten()?;
            if input.kind() != kind || input.size() != size {
                return None;
            }

            // Check the larger working layout before allocating or unpacking an RGBA plane
            let (bytes, _) = self.blur_sizes(size, kind, passes, uv_slope.is_some())?;
            let unpack = kind == Kind::Color && matches!(input, MaterialInput::Device(_));
            let (buffer, uploaded, reused) = match input {
                MaterialInput::Device(input) => {
                    let plane = input.plane.as_any().downcast_ref::<BufferPlane>()?;
                    if plane.device != self.opened.device || input.kind != plane.kind || plane.size != size {
                        return None;
                    }
                    let source = if unpack { self.convert_color(size, &plane.buffer, false, cancelled)? } else { plane.buffer.clone() };
                    (source, 0, plane.buffer.size())
                }
                MaterialInput::Host(image) if image.integer_sampling() && image.is_portable_unorm() => {
                    if let Some(resident) = self.resident(image) {
                        (resident.clone(), 0, resident.size())
                    } else {
                        (super::upload_plane(&self.opened.device, "Blur input", image)?, bytes, 0)
                    }
                }
                MaterialInput::Host(_) => return None,
            };
            let job = self.submit_resident(size, kind, &buffer, passes, uv_slope, maximum, cancelled)?;
            if unpack {
                self.scratch.recycle(buffer);
            }
            let output = if kind == Kind::Color {
                let packed = self.convert_color(size, &job.output, true, cancelled)?;
                self.scratch.recycle(job.output);
                packed
            } else {
                job.output
            };
            let stats = BlurExecution {
                adapter: self.name.clone(),
                dispatches: job.dispatches + u32::from(unpack) + u32::from(kind == Kind::Color),
                input_upload_bytes: uploaded,
                reused_input_bytes: reused,
                device_copy_bytes: job.device_copy_bytes,
                readback_bytes: 0,
                window_uploads: job.window_uploads,
                setup_ms: 0.0,
                encode_ms: start.elapsed().as_secs_f64() * 1000.0,
                submit_to_host_ms: 0.0,
                device_pass_ms: None,
            };
            return Some((self.device_plane(output, size, kind), stats));
        }
        let device = &self.opened.device;
        let limits = device.limits();
        let bytes = u64::from(size[0]) * u64::from(size[1]) * if kind == Kind::Gray { 4 } else { 8 };
        if limits.max_storage_buffers_per_shader_stage < 5
            || bytes > limits.max_buffer_size.min(limits.max_storage_buffer_binding_size)
            || size.into_iter().any(|side| side.div_ceil(WORKGROUP_SIDE) > limits.max_compute_workgroups_per_dimension)
            || cancelled()
        {
            return None;
        }
        let input = |index: usize| inputs.get(index).copied().flatten();
        if let MaterialPass::Levels { curve } = pass {
            if curve.table_bytes() > limits.max_buffer_size.min(limits.max_storage_buffer_binding_size) {
                return None;
            }
            if let Some(MaterialInput::Host(image)) = input(0) {
                if !image.integer_sampling() || !image.is_portable_unorm() {
                    return None;
                }
                // Integer sampling also tags intermediate images with fractional values
                let mut canonical = true;
                image.visit_float_samples(|samples| {
                    canonical &= samples.iter().all(|&value| ((value * 65535.0).round() / 65535.0).to_bits() == value.to_bits());
                });
                if !canonical {
                    return None;
                }
            }
        }
        let previous = |input| match input {
            MaterialInput::Host(image) if image.integer_sampling() && image.is_portable_unorm() => self.resident(image).cloned(),
            _ => None,
        };
        let previous = [input(0).and_then(previous), input(1).and_then(previous), input(2).and_then(previous)];
        let material = self.material_device.get_or_insert_with(|| MaterialDevice::new(device));
        material.uploads.retain(|(backing, _)| backing.is_live());
        let mut uploaded = 0;
        let mut reused = 0;
        let empty = material.empty.clone();
        // Bind every port, but count a plane only on its first encounter in this dispatch
        let mut seen = [None, None, None];
        let mut load = |i: usize, input| {
            let before = uploaded;
            let (mode, buffer) = material.input(device, input, previous[i].clone(), &mut uploaded)?;
            if uploaded == before && !seen.iter().flatten().any(|prior| prior == &buffer) {
                reused += buffer.size();
            }
            seen[i] = Some(buffer.clone());
            Some((mode, buffer))
        };
        let (a_mode, a) = if let Some(source) = input(0) { load(0, source)? } else { (0, empty.clone()) };
        let (operation, parameters, (b_mode, b), (mask_mode, mask)) = match pass {
            MaterialPass::Blur { .. } | MaterialPass::AxisBlur { .. } | MaterialPass::ShearedBlur { .. } => return None,
            MaterialPass::Distance { radius, tile, units, metric, combine, .. } => {
                let source = if let Some(input) = input(1) { load(1, input)? } else { (0, empty.clone()) };
                let tiling = u32::from(tile[0]) | (u32::from(tile[1]) << 1);
                let inverse = if *radius >= 0.5 * units[0].min(units[1]) { radius.recip() } else { 0.0 };
                ([17, tiling, *metric as u32, u32::from(*combine)], [units[0], units[1], *radius, inverse].map(f32::to_bits), source, (0, empty.clone()))
            }
            MaterialPass::Bitmap => {
                ([18, (1.0 / size[0] as f32).to_bits(), (1.0 / size[1] as f32).to_bits(), 0], [0; 4], (0, empty.clone()), (0, empty.clone()))
            }
            MaterialPass::LinearBitmap { tile } => ([19, u32::from(*tile), 0, 0], [0; 4], (0, empty.clone()), (0, empty.clone())),
            MaterialPass::Copy => ([15, 0, 0, 0], [0; 4], (0, empty.clone()), (0, empty.clone())),
            MaterialPass::ShortBlur { delta, tile, center, edge } => (
                [14, u32::from(tile[0]), u32::from(tile[1]), 0],
                [delta[0], delta[1], *center, *edge].map(f32::to_bits),
                (0, empty.clone()),
                (0, empty.clone()),
            ),
            MaterialPass::Blend { mode, opacity, alpha, color_blending } => {
                let bg = if let Some(input) = input(1) { load(1, input)? } else { (0, empty.clone()) };
                let mask = if let Some(input) = input(2) { load(2, input)? } else { (0, empty.clone()) };
                ([0, *mode as u32, u32::from(*alpha), *color_blending as u32], [opacity.to_bits(), 0, 0, 0], bg, mask)
            }
            MaterialPass::Gradient { table, tile } => {
                let b = super::upload_plane(device, "Material gradient table", table)?;
                ([1, u32::from(*tile), 0, 0], [table.width(), 0, 0, 0], (RGBA_FLOAT, b), (0, empty.clone()))
            }
            MaterialPass::Curve { table, tile } => {
                let b = super::upload_plane(device, "Material curve table", table)?;
                ([12, u32::from(*tile), 0, 0], [table.width(), 0, 0, 0], (GRAY_FLOAT, b), (0, empty.clone()))
            }
            MaterialPass::GradientDynamic { position, vertical, tile } => {
                ([13, u32::from(*vertical), u32::from(*tile), 0], [position.to_bits(), 0, 0, 0], load(1, input(1)?)?, (0, empty.clone()))
            }
            MaterialPass::Levels { curve } => {
                let table = curve.table();
                let b = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Material levels table"),
                    contents: bytemuck::cast_slice(&table),
                    usage: Usage::STORAGE,
                });
                ([3, 0, 0, 0], [0; 4], (GRAY_FLOAT, b), (0, empty.clone()))
            }
            MaterialPass::Grayscale { weights, flatten, matte } => {
                ([5, u32::from(*flatten), matte.to_bits(), 0], weights.map(f32::to_bits), (0, empty.clone()), (0, empty.clone()))
            }
            MaterialPass::Shuffle { selectors, tile } => {
                let second = if let Some(input) = input(1) { load(1, input)? } else { (0, empty.clone()) };
                ([6, u32::from(*tile), 0, 0], *selectors, second, (0, empty.clone()))
            }
            MaterialPass::Svg { background, tile } => {
                let fg = if let Some(input) = input(1) { load(1, input)? } else { (0, empty.clone()) };
                let parameters = background.unwrap_or_default().map(f32::to_bits);
                ([21, u32::from(*tile), 0, u32::from(background.is_some())], parameters, fg, (0, empty.clone()))
            }
            MaterialPass::Text { geometry, background, tile } => {
                let contents = bytemuck::cast_slice(geometry);
                if contents.is_empty() || contents.len() as u64 > limits.max_buffer_size.min(limits.max_storage_buffer_binding_size) {
                    return None;
                }
                let strokes = super::initialized_buffer(device, "Text strokes", Usage::STORAGE, contents)?;
                uploaded += strokes.size();
                let parameters = background.unwrap_or_default().map(f32::to_bits);
                ([20, u32::from(*tile), 0, u32::from(background.is_some())], parameters, (0, strokes), (0, empty.clone()))
            }
            MaterialPass::Sharpen { weights: [horizontal, vertical, center], tile } => (
                [7, u32::from(tile[0]), u32::from(tile[1]), 0],
                [horizontal.to_bits(), vertical.to_bits(), center.to_bits(), 0],
                (0, empty.clone()),
                (0, empty.clone()),
            ),
            MaterialPass::Hsl { shifts: [hue, saturation, lightness] } => {
                ([8, 0, 0, 0], [hue.to_bits(), saturation.to_bits(), lightness.to_bits(), 0], (0, empty.clone()), (0, empty.clone()))
            }
            MaterialPass::Emboss { highlight, shadow, tile, .. } => {
                let repeat = u32::from(tile[0]) | (u32::from(tile[1]) << 1);
                let [r, g, b] = highlight.map(f32::to_bits);
                let [sr, sg, sb] = shadow.map(f32::to_bits);
                ([11, r, g, b], [sr, sg, sb, repeat], load(1, input(1)?)?, (0, empty.clone()))
            }
            MaterialPass::Warp { scale, tile, directional, nearest } => {
                let gradient = load(1, input(1)?)?;
                let repeat = u32::from(tile[0]) | (u32::from(tile[1]) << 1);
                (
                    [9, repeat, u32::from(*directional), u32::from(*nearest)],
                    [scale[0].to_bits(), scale[1].to_bits(), input(0)?.size()[0], input(0)?.size()[1]],
                    gradient,
                    (0, empty.clone()),
                )
            }
            MaterialPass::Transform { nearest, transpose, tile, source, scale, translation } => (
                [10, source[0], source[1], u32::from(*nearest) | (u32::from(*transpose) << 1) | (u32::from(tile[0]) << 2) | (u32::from(tile[1]) << 3)],
                [scale[0], scale[1], translation[0], translation[1]].map(f32::to_bits),
                (0, empty.clone()),
                (0, empty.clone()),
            ),
            MaterialPass::AffineTransform { nearest, matrix, translation } => (
                [16, translation[0].to_bits(), translation[1].to_bits(), u32::from(*nearest)],
                matrix.map(f32::to_bits),
                (0, empty.clone()),
                (0, empty.clone()),
            ),
            MaterialPass::Uniform { color } => ([4, 0, 0, 0], color.map(f32::to_bits), (0, empty.clone()), (0, empty.clone())),
            MaterialPass::Normal { intensity, directx, tile, height_alpha } => {
                ([2, u32::from(*directx), u32::from(*tile), u32::from(*height_alpha)], [intensity.to_bits(), 0, 0, 0], (0, empty.clone()), (0, empty.clone()))
            }
        };
        // Emboss has no mask, so both spare input words can carry the full precision light vector
        let [aw, ah] = input(0).map_or(size, |image| image.size());
        let [bw, bh] = input(1).map_or(size, |image| image.size());
        let inputs = match pass {
            MaterialPass::Emboss { light, .. } => [a_mode, b_mode, light[0].to_bits(), light[1].to_bits()],
            MaterialPass::Warp { .. } => [a_mode, b_mode, input(1)?.size()[0], input(1)?.size()[1]],
            _ => [a_mode, b_mode, mask_mode, 0],
        };
        let settings = [[size[0], size[1], maximum, kind.channels() as u32], inputs, operation, parameters, [aw, ah, bw, bh]];
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Material filter settings"),
            contents: bytemuck::cast_slice(&settings),
            usage: Usage::UNIFORM,
        });
        let output = buffer(device, "Material intermediate", bytes, Usage::STORAGE | Usage::COPY_SRC);
        let mut encoder = device.create_command_encoder(&Default::default());
        let (mask, coefficients, dispatches, storage) = if let MaterialPass::Distance { jumps, .. } = pass {
            let distance = material.distance.get_or_init(|| DistanceDevice::new(device, &material.module));
            let sites = distance.propagate(device, &mut encoder, &a, &self.normalized, settings, jumps, cancelled)?;
            let bytes = output.size() + 2 * sites.size();
            (sites, &distance.roots, 2 + jumps.len() as u32, bytes)
        } else {
            (mask, &material.reciprocal, 1, output.size())
        };
        let bound = [&uniform, &a, &b, &mask, &output, &self.normalized, coefficients];
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Material filter inputs"),
            layout: &material.pipeline.get_bind_group_layout(0),
            entries: &std::array::from_fn::<_, 7, _>(|slot| wgpu::BindGroupEntry { binding: slot as u32, resource: bound[slot].as_entire_binding() }),
        });
        {
            let mut compute = encoder.begin_compute_pass(&Default::default());
            compute.set_pipeline(&material.pipeline);
            compute.set_bind_group(0, &binding, &[]);
            compute.dispatch_workgroups(size[0].div_ceil(WORKGROUP_SIDE), size[1].div_ceil(WORKGROUP_SIDE), 1);
        }
        if cancelled() || self.opened.health.fault().is_some() {
            return None;
        }
        self.submit_plane(encoder, storage, cancelled)?;
        let execution = BlurExecution {
            adapter: self.name.clone(),
            dispatches,
            input_upload_bytes: uploaded,
            reused_input_bytes: reused,
            device_copy_bytes: 0,
            readback_bytes: 0,
            window_uploads: 0,
            setup_ms: 0.0,
            encode_ms: start.elapsed().as_secs_f64() * 1000.0,
            submit_to_host_ms: 0.0,
            device_pass_ms: None,
        };
        Some((self.device_plane(output, size, kind), execution))
    }
}
