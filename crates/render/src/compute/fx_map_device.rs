use super::{blur_device::BlurDevice, fx_map_float_plane::FxMapFloatPlane, fx_map_pipelines::FxMapPipelines, material_device::BufferPlane};
use craft_texture::Kind;
use materialcraft_core::OutputFormat;
use materialcraft_nodes::{
    atomic::{BlurExecution, MaterialInput, MaterialPlane},
    pattern::{GpuRaster, TILE_SIDE, next_filter_size},
};
use std::{sync::Arc, time::Instant};
use wgpu::{BufferUsages as Usage, util::DeviceExt};

fn precision(format: OutputFormat) -> u32 {
    match format {
        OutputFormat::F32 => 0,
        OutputFormat::F16 => 16,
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

impl BlurDevice {
    pub(super) fn fx_map(&mut self, batch: &GpuRaster<'_>, maximum: u32, cancelled: &dyn Fn() -> bool) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        let start = Instant::now();
        let device = &self.opened.device;
        let limits = device.limits();
        let limit = limits.max_buffer_size.min(limits.max_storage_buffer_binding_size);
        let groups = batch.size.map(|side| side.div_ceil(TILE_SIDE));
        let channels = batch.kind.channels() as u32;
        let stride = if maximum <= 16 {
            channels * 4
        } else if batch.kind == Kind::Gray {
            4
        } else {
            8
        };
        let output_bytes = u64::from(batch.size[0]) * u64::from(batch.size[1]) * u64::from(stride);
        if cancelled()
            || limits.max_storage_buffers_per_shader_stage < 4
            || output_bytes > limit
            || groups.into_iter().any(|count| count > limits.max_compute_workgroups_per_dimension)
        {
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
                if next == current {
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
        let atlas_bytes = atlas_words.max(4).checked_mul(4)?;
        let mut words = bytemuck::cast_slice::<_, u32>(&batch.stamps).to_vec();
        let bins_start = u32::try_from(words.len()).ok()?;
        words.extend_from_slice(&batch.tiles);
        let descriptors_start = u32::try_from(words.len()).ok()?;
        words.extend_from_slice(bytemuck::cast_slice(&descriptors));
        if atlas_bytes > limit || words.len() as u64 * 4 > limit {
            return None;
        }
        let pipelines = self.fx_map_pipeline.get_or_insert_with(|| FxMapPipelines::new(device));
        if self.opened.health.fault().is_some() {
            return None;
        }
        let populate = |label, contents: &[u8], usage| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage });
        let metadata = populate("FX-Map stamps and tiles", bytemuck::cast_slice(&words), Usage::STORAGE);
        // A single already sampled float plane can be bound directly, including streamed accumulators
        let used: Vec<_> = descriptors.iter().enumerate().filter(|(_, description)| description[3] != 0).map(|(index, _)| index).collect();
        let direct = if levels.is_empty() && used.len() == 1 {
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
        let atlas = direct.as_ref().map(|(buffer, _, _)| buffer.clone()).unwrap_or_else(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("FX-Map input levels"),
                size: atlas_bytes,
                usage: Usage::STORAGE | Usage::COPY_DST,
                mapped_at_creation: false,
            })
        });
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
            if !packed {
                encoder.copy_buffer_to_buffer(&buffer, 0, &atlas, u64::from(base_offsets[index]) * 4, buffer.size());
                copied += buffer.size();
            } else {
                let size = input.size();
                let params = [[size[0], size[1], base_offsets[index], 3], [0; 4], [0; 4]];
                let settings = populate("FX-Map input conversion", bytemuck::bytes_of(&params), Usage::UNIFORM);
                let buffers = [&settings, &buffer, &atlas, &self.normalized];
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
        for (source, destination, maximum, background) in levels {
            let tiling = if background != 0 { u32::from(batch.tiling[0]) | (u32::from(batch.tiling[1]) << 1) } else { 0 };
            let params = [source, destination, [maximum, background, tiling, 0]];
            let settings = populate("FX-Map input filtering", bytemuck::bytes_of(&params), Usage::UNIFORM);
            let buffers = [&settings, &atlas, &self.normalized];
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("FX-Map input filtering"),
                layout: &pipelines.reduce.get_bind_group_layout(0),
                entries: &buffers
                    .iter()
                    .enumerate()
                    .map(|(slot, buffer)| wgpu::BindGroupEntry { binding: [0, 2, 3][slot], resource: buffer.as_entire_binding() })
                    .collect::<Vec<_>>(),
            });
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipelines.reduce);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups(destination[1].div_ceil(TILE_SIDE), destination[2].div_ceil(TILE_SIDE), 1);
            dispatches += 1;
        }
        let settings = [[batch.size[0], batch.size[1], maximum, channels], [bins_start, descriptors_start, 0, 0], batch.background.map(f32::to_bits), [0; 4]];
        let settings = populate("FX-Map settings", bytemuck::bytes_of(&settings), Usage::UNIFORM);
        let buffers = [&settings, &metadata, &atlas, &output, &self.normalized];
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("FX-Map bindings"),
            layout: &pipelines.draw.get_bind_group_layout(0),
            entries: &std::array::from_fn::<_, 5, _>(|slot| wgpu::BindGroupEntry { binding: slot as u32, resource: buffers[slot].as_entire_binding() }),
        });
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipelines.draw);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups(groups[0], groups[1], 1);
        }
        if cancelled() || self.opened.health.fault().is_some() {
            return None;
        }
        self.submit_plane(encoder, output.size() + atlas_bytes, cancelled)?;
        let stats = BlurExecution {
            adapter: self.name.clone(),
            dispatches: dispatches + 1,
            input_upload_bytes: uploaded,
            reused_input_bytes: reused,
            device_copy_bytes: copied,
            readback_bytes: 0,
            window_uploads: 0,
            setup_ms: 0.0,
            encode_ms: start.elapsed().as_secs_f64() * 1000.0,
            submit_to_host_ms: 0.0,
            device_pass_ms: None,
        };
        let plane = self.device_plane(output, batch.size, batch.kind);
        let plane: Arc<dyn MaterialPlane> = if maximum <= 16 { Arc::new(FxMapFloatPlane { stored: plane, size: batch.size, kind: batch.kind }) } else { plane };
        Some((plane, stats))
    }
}

#[cfg(test)]
#[path = "fx_map_device.test.rs"]
mod tests;
