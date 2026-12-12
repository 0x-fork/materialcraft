use super::{blur_device::BlurDevice, buffer_plane::BufferPlane, fx_map_float_plane::FxMapFloatPlane, fx_map_pipelines::FxMapPipelines};
use craft_texture::Kind;
use materialcraft_core::OutputFormat;
use materialcraft_nodes::{
    atomic::{BlurExecution, MaterialInput, MaterialPlane},
    pattern::{GpuRaster, TILE_SIDE, next_filter_size},
};
use std::{sync::Arc, time::Instant};
use wgpu::{BufferUsages as Usage, util::DeviceExt};

// FX-Map encodes floating precision below the normalized channel maxima
const HALF_FLOAT: u32 = 16;

pub(super) fn precision(format: OutputFormat) -> u32 {
    match format {
        OutputFormat::F32 => 0,
        OutputFormat::F16 => HALF_FLOAT,
        OutputFormat::U8 => 255,
        _ => 65535,
    }
}

fn flags(kind: Kind, integer: bool, format: OutputFormat) -> u32 {
    let format = match format {
        OutputFormat::F32 => 0,
        OutputFormat::F16 => 1,
        OutputFormat::U8 => 2,
        _ => 3,
    };
    kind.channels() as u32 | (u32::from(integer) << 3) | (format << 4)
}

// Prefer boundaries between images. A single bitmap can also split before its first mip.
fn first_atlas_words(total: u32, offsets: &[u32], limit_bytes: u64, storage_slots: u32) -> Option<u32> {
    let fits = |words| u64::from(words) * 4 <= limit_bytes;
    if fits(total) {
        return Some(total);
    }

    if storage_slots < 5 {
        return None;
    }

    offsets.iter().copied().rev().find(|&offset| offset > 0 && offset < total && fits(offset) && fits(total - offset))
}

// Only unbounded blends require an overflow check after each stamp
// Quantization could hide an earlier overflow
fn accumulation_bound(batch: &GpuRaster<'_>, inputs: &[Option<MaterialInput<'_>>], descriptors: &[[u32; 4]]) -> f64 {
    let magnitude = |value: f32| if value.is_finite() { f64::from(value.abs()) } else { f64::INFINITY };
    let bounds: Vec<_> = inputs
        .iter()
        .zip(descriptors)
        .map(|(input, descriptor)| {
            if descriptor[3] == 0 {
                return 0.0;
            }

            match input {
                Some(MaterialInput::Device(image)) => image.plane.as_any().downcast_ref::<FxMapFloatPlane>().map_or(1.0, |plane| plane.magnitude_bound),
                Some(MaterialInput::Host(image)) => {
                    let mut peak = 0.0;
                    image.visit_float_samples(|samples| peak = samples.iter().copied().map(magnitude).fold(peak, f64::max));
                    peak
                }
                None => 0.0,
            }
        })
        .collect();
    let mut rgb = if descriptors[0][3] != 0 { bounds[0].max(1.0) } else { batch.background.into_iter().map(magnitude).fold(0.0, f64::max) };
    let mut alpha = rgb;
    let limit = f64::from(f32::MAX) / 4.0;

    // Bell and ring polynomial coefficients sum in magnitude to 16 and 27
    // Cover seven rounded operations and the fade with a signed margin
    const COVERAGE_MARGIN_ULPS: f64 = 256.0;
    const BLEND_OPERATIONS: f64 = 8.0;
    let skirt = COVERAGE_MARGIN_ULPS * f64::from(f32::EPSILON);
    let rounding = 1.0 + BLEND_OPERATIONS * f64::from(f32::EPSILON);
    for stamp in &batch.stamps {
        let tint = stamp[16..19].iter().map(|&word| magnitude(f32::from_bits(word))).fold(0.0, f64::max);
        let opacity = f64::from(f32::from_bits(stamp[19]));
        let variation = f64::from(f32::from_bits(stamp[13]));
        let additive = stamp[11] == 0;

        // Image alpha can scale RGB twice and stamp alpha only once
        let (low, high, scale, offset) = match stamp[12] {
            10 => {
                let end = 1.0 - variation.max(0.0);
                (end.min(0.0), end.max(0.0), end.abs(), 0.0)
            }
            17 | 18 => (0.0, 1.0 + skirt, 1.0 + skirt, variation),
            256.. => {
                let image = bounds.get(stamp[20] as usize).copied().unwrap_or(f64::INFINITY).max(1.0);
                if !image.is_finite() {
                    return f64::INFINITY;
                }

                let scale = if batch.kind == Kind::Gray {
                    image + 2.0
                } else if stamp[22] != 0 {
                    image
                } else {
                    image * (image + 2.0)
                };

                // The shader premultiplies before a small tint can reduce the product
                if scale > limit {
                    return f64::INFINITY;
                }

                (-image, image, scale, 0.0)
            }
            _ => (-skirt, 1.0 + skirt, 1.0 + skirt, 0.0),
        };
        let foreground = (scale * tint + offset.abs()) * rounding;
        if batch.kind == Kind::Gray {
            rgb = if additive { (rgb + foreground) * rounding } else { rgb.max(foreground) };
        } else {
            // Both alpha blends compute a + background * (1 - a)
            // Allow for missed pixels and rounding of a * (1 - background) + background
            let peak = low.abs().max(high.abs()) * opacity.abs() + offset.abs();
            let remaining = |coverage: f64| (1.0 - (coverage * opacity + offset)).abs();
            let gain = remaining(low).max(remaining(high)).max(1.0) + peak * (rounding - 1.0);
            alpha = (alpha * gain + peak) * rounding;
            rgb = (rgb * if additive { 1.0 } else { gain } + foreground) * rounding;
        }
        if !rgb.is_finite() || !alpha.is_finite() || rgb.max(alpha) > limit {
            return f64::INFINITY;
        }
    }
    rgb.max(alpha)
}

impl BlurDevice {
    pub(super) fn fx_map(&mut self, batch: &GpuRaster<'_>, maximum: u32, cancelled: &dyn Fn() -> bool) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        let start = Instant::now();
        let device = &self.opened.device;
        let limits = device.limits();
        let limit = limits.max_buffer_size.min(limits.max_storage_buffer_binding_size);
        let groups = batch.size.map(|side| side.div_ceil(TILE_SIDE));
        let exceeds_limit = |size: [u32; 2]| size.into_iter().any(|side| side.div_ceil(TILE_SIDE) > limits.max_compute_workgroups_per_dimension);
        let channels = batch.kind.channels() as u32;
        let stride = if maximum <= HALF_FLOAT {
            channels * 4
        } else if batch.kind == Kind::Gray {
            4
        } else {
            8
        };
        let output_bytes = u64::from(batch.size[0]) * u64::from(batch.size[1]) * u64::from(stride);
        if cancelled() || limits.max_storage_buffers_per_shader_stage < 4 || output_bytes > limit || exceeds_limit(batch.size) {
            return None;
        }

        let inputs: Vec<_> = std::iter::once(batch.source).chain(batch.images.iter().copied()).collect();
        let mut descriptors = vec![[0_u32; 4]; inputs.len()];
        let mut base_offsets = vec![0_u32; inputs.len()];
        let mut levels = Vec::new();
        let mut atlas_words = 0_u64;
        for (index, input) in inputs.iter().enumerate() {
            let Some(input) = input.filter(|input| input.kind() == batch.kind) else { continue };
            if index != 0 && !batch.stamps.iter().any(|stamp| stamp[20] == index as u32) {
                continue;
            }

            let size = input.size();
            let format = batch.input_formats.get(index).copied().unwrap_or(match input {
                MaterialInput::Host(image) if !image.integer_sampling() => OutputFormat::F32,
                MaterialInput::Device(image) => image.format,
                _ => OutputFormat::U16,
            });
            let integer = match input {
                MaterialInput::Host(image) => image.integer_sampling(),
                MaterialInput::Device(image) => matches!(image.format, OutputFormat::Inherit | OutputFormat::U8 | OutputFormat::U16),
            };
            let mut description = [u32::try_from(atlas_words).ok()?, size[0], size[1], flags(batch.kind, integer, format)];
            base_offsets[index] = description[0];
            descriptors[index] = description;
            atlas_words = atlas_words.checked_add(u64::from(size[0]) * u64::from(size[1]) * u64::from(channels))?;
            let mut current = (size[0], size[1]);
            let target = (batch.size[0], batch.size[1]);
            let mipmaps = batch.stamps.iter().any(|stamp| stamp[20] == index as u32 && stamp[21] == 0);
            while if index == 0 { current != target } else { mipmaps && current != (1, 1) } {
                let resize = index == 0;
                let next = if resize { next_filter_size(current, target) } else { (current.0.div_ceil(2), current.1.div_ceil(2)) };
                if next == current || exceeds_limit([next.0, next.1]) {
                    return None;
                }

                let output_format = if index == 0 { batch.resize_format } else { format };
                let destination = [
                    u32::try_from(atlas_words).ok()?,
                    next.0,
                    next.1,
                    flags(batch.kind, matches!(output_format, OutputFormat::Inherit | OutputFormat::U8 | OutputFormat::U16), output_format),
                ];
                levels.push((description, destination, precision(output_format), u32::from(resize)));
                atlas_words = atlas_words.checked_add(u64::from(next.0) * u64::from(next.1) * u64::from(channels))?;
                description = destination;
                current = next;
            }
            if index == 0 {
                descriptors[0] = description;
            }
        }
        let atlas_words = u32::try_from(atlas_words.max(4)).ok()?;
        let used: Vec<_> = descriptors.iter().enumerate().filter(|(_, description)| description[3] != 0).map(|(index, _)| index).collect();

        // A second binding lets the first reduction read the original bitmap without duplicating it
        let separate_mips = limits.max_storage_buffers_per_shader_stage >= 5 && matches!(levels.first(), Some((_, _, _, 0)));
        if separate_mips
            && used.len() == 1
            && let Some((_, first_mip, _, _)) = levels.first()
        {
            // The plane and its mip chain can each fit even when their sum exceeds one storage binding.
            base_offsets.push(first_mip[0]);
        }
        let mut split = first_atlas_words(atlas_words, &base_offsets, limit, limits.max_storage_buffers_per_shader_stage)?;
        let atlas_bytes = u64::from(atlas_words) * 4;
        let magnitude_bound = accumulation_bound(batch, &inputs, &descriptors);
        let checked = !batch.stamps.is_empty() && !magnitude_bound.is_finite();

        // Keep all indices relative to the stamp array, after the optional status word
        let stamps = bytemuck::cast_slice::<_, u32>(&batch.stamps);
        let bins_start = u32::try_from(stamps.len()).ok()?;
        let tiles = u32::try_from(batch.tiles.len()).ok()?;
        let descriptors_start = bins_start.checked_add(tiles)?;
        let descriptions = bytemuck::cast_slice::<_, u32>(&descriptors);
        let length = descriptors_start as usize + descriptions.len() + usize::from(checked);
        if length as u64 * 4 > limit {
            return None;
        }

        let mut words = Vec::with_capacity(length);
        if checked {
            words.push(0);
        }
        words.extend_from_slice(stamps);
        words.extend_from_slice(&batch.tiles);
        words.extend_from_slice(descriptions);
        let pipelines = self.fx_map_pipeline.get_or_insert_with(|| FxMapPipelines::new(device));
        if self.opened.health.fault().is_some() {
            return None;
        }

        let populate = |label, contents: &[u8], usage| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage });
        let metadata = populate("FX-Map stamps and tiles", bytemuck::cast_slice(&words), Usage::STORAGE | Usage::COPY_SRC);

        // A single already sampled float plane can be bound directly, including streamed accumulators
        let direct = if (levels.is_empty() || separate_mips) && used.len() == 1 {
            match inputs[used[0]]? {
                MaterialInput::Host(image) => Some((super::upload_plane(device, "FX-Map input", image)?, super::plane_bytes(image) as u64, 0)),
                MaterialInput::Device(image) => {
                    let storage = image
                        .plane
                        .as_any()
                        .downcast_ref::<FxMapFloatPlane>()
                        .map(|plane| &plane.stored)
                        .or_else(|| (image.kind == Kind::Gray).then_some(&image.plane));
                    storage
                        .and_then(|storage| storage.as_any().downcast_ref::<BufferPlane>())
                        .filter(|plane| &plane.device == device && plane.health.fault().is_none())
                        .map(|plane| (plane.buffer.clone(), 0, plane.buffer.size()))
                }
            }
        } else {
            None
        };
        if direct.is_some()
            && let Some((_, first_mip, _, _)) = levels.first()
        {
            split = first_mip[0];
        }

        let allocate = |words: u32| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("FX-Map input levels"),
                size: u64::from(words) * 4,
                usage: Usage::STORAGE | Usage::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let atlas = direct.as_ref().map(|(buffer, _, _)| buffer.clone()).unwrap_or_else(|| allocate(split));
        let second = (atlas_words > split).then(|| allocate(atlas_words - split));
        let binding = |offset: u32| match &second {
            Some(other) if offset >= split => (other, split),
            _ => (&atlas, 0),
        };
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("FX-Map output"),
            size: output_bytes,
            usage: Usage::STORAGE | Usage::COPY_SRC,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut uploaded = (words.len() * 4 + 64) as u64 + direct.as_ref().map_or(0, |(_, bytes, _)| *bytes);
        let mut reused = direct.as_ref().map_or(0, |(_, _, bytes)| *bytes);
        let mut copied = 0;
        let mut dispatches = 0;
        for (index, input) in inputs.iter().enumerate() {
            if direct.is_some() {
                break;
            }

            if descriptors[index][3] == 0 {
                continue;
            }

            let input = (*input)?;
            let (buffer, packed) = match input {
                MaterialInput::Device(image) => {
                    let (storage, floating) =
                        if let Some(float) = image.plane.as_any().downcast_ref::<FxMapFloatPlane>() { (&float.stored, true) } else { (&image.plane, false) };
                    let plane = storage.as_any().downcast_ref::<BufferPlane>()?;
                    if &plane.device != device || plane.health.fault().is_some() {
                        return None;
                    }

                    reused += plane.buffer.size();
                    (plane.buffer.clone(), batch.kind == Kind::Color && !floating)
                }
                MaterialInput::Host(image) => {
                    let bytes = super::plane_bytes(image) as u64;
                    if bytes > limit {
                        return None;
                    }

                    uploaded += bytes;
                    (super::upload_plane(device, "FX-Map input", image)?, false)
                }
            };
            let (atlas, start) = binding(base_offsets[index]);
            let base = base_offsets[index] - start;
            if !packed {
                encoder.copy_buffer_to_buffer(&buffer, 0, atlas, u64::from(base) * 4, buffer.size());
                copied += buffer.size();
            } else {
                let size = input.size();
                if exceeds_limit(size) {
                    return None;
                }

                let params = [[size[0], size[1], base, 3], [0; 4], [0; 4]];
                let settings = populate("FX-Map input conversion", bytemuck::bytes_of(&params), Usage::UNIFORM);
                let buffers = [&settings, &buffer, atlas, &self.normalized];
                let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("FX-Map input conversion"),
                    layout: &pipelines.upload.get_bind_group_layout(0),
                    entries: &std::array::from_fn::<_, 4, _>(|slot| wgpu::BindGroupEntry { binding: slot as u32, resource: buffers[slot].as_entire_binding() }),
                });
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipelines.upload);
                pass.set_bind_group(0, &bindings, &[]);
                pass.dispatch_workgroups(size[0].div_ceil(TILE_SIDE), size[1].div_ceil(TILE_SIDE), 1);
                dispatches += 1;
            }
        }
        for (mut source, mut destination, maximum, background) in levels {
            if cancelled() {
                return None;
            }

            let (target, start) = binding(destination[0]);
            let external = source[0] < start;
            if !external {
                source[0] -= start;
            }
            destination[0] -= start;
            let tiling = if background != 0 { u32::from(batch.tiling[0]) | (u32::from(batch.tiling[1]) << 1) } else { 0 };
            let params = [source, destination, [maximum, background, tiling, u32::from(external)]];
            let settings = populate("FX-Map input filtering", bytemuck::bytes_of(&params), Usage::UNIFORM);

            // In-place reductions cannot also bind their writable atlas for read-only access
            let base = if external { &atlas } else { &self.normalized };
            let buffers = [&settings, base, target, &self.normalized];
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("FX-Map input filtering"),
                layout: &pipelines.reduce.get_bind_group_layout(0),
                entries: &std::array::from_fn::<_, 4, _>(|slot| wgpu::BindGroupEntry { binding: slot as u32, resource: buffers[slot].as_entire_binding() }),
            });
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipelines.reduce);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups(destination[1].div_ceil(TILE_SIDE), destination[2].div_ceil(TILE_SIDE), 1);
            dispatches += 1;
        }
        let settings =
            [[batch.size[0], batch.size[1], maximum, channels], [bins_start, descriptors_start, split, 0], batch.background.map(f32::to_bits), [0; 4]];
        let settings = populate("FX-Map settings", bytemuck::bytes_of(&settings), Usage::UNIFORM);
        let (draw, exponentials) = pipelines.raster(device, checked, second.is_some());
        let buffers = [&settings, &metadata, &atlas, &output, &self.normalized];
        let mut entries = buffers
            .into_iter()
            .chain(second.as_ref())
            .enumerate()
            .map(|(slot, buffer)| wgpu::BindGroupEntry { binding: slot as u32, resource: buffer.as_entire_binding() })
            .collect::<Vec<_>>();
        entries.push(wgpu::BindGroupEntry { binding: 6, resource: exponentials.as_entire_binding() });
        let bindings =
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("FX-Map bindings"), layout: &draw.get_bind_group_layout(0), entries: &entries });
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(draw);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups(groups[0], groups[1], 1);
        }
        if cancelled() || self.opened.health.fault().is_some() {
            return None;
        }

        let encoded = start.elapsed();
        if checked {
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("FX-Map overflow check"),
                size: 4,
                usage: Usage::MAP_READ | Usage::COPY_DST,
                mapped_at_creation: false,
            });
            encoder.copy_buffer_to_buffer(&metadata, 0, &readback, 0, 4);
            self.submit_checked_plane(encoder, output.size() + atlas_bytes + metadata.size(), &readback, cancelled)?;
        } else {
            self.submit_plane(encoder, output.size() + atlas_bytes, cancelled)?;
        }
        let stats = BlurExecution {
            adapter: self.name.clone(),
            dispatches: dispatches + 1,
            input_upload_bytes: uploaded,
            reused_input_bytes: reused,
            device_copy_bytes: copied,
            readback_bytes: u64::from(checked) * 4,
            window_uploads: 0,
            setup_ms: 0.0,
            encode_ms: encoded.as_secs_f64() * 1000.0,
            submit_to_host_ms: if checked { (start.elapsed() - encoded).as_secs_f64() * 1000.0 } else { 0.0 },
            device_pass_ms: None,
        };
        let plane = self.device_plane(output, batch.size, batch.kind);
        let plane: Arc<dyn MaterialPlane> =
            if maximum <= HALF_FLOAT { Arc::new(FxMapFloatPlane { magnitude_bound, stored: plane, size: batch.size, kind: batch.kind }) } else { plane };
        Some((plane, stats))
    }
}

#[cfg(test)]
#[path = "fx_map_device.test.rs"]
mod tests;
