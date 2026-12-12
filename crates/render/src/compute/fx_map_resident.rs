use super::{blur_device::BlurDevice, function_device::scoped, fx_map_float_plane::FxMapFloatPlane, initialized_buffer};
use craft_texture::Kind;
use materialcraft_nodes::{
    atomic::{BlurExecution, MaterialPlane},
    pattern::{GpuTraversal, ResidentQuadrants, TRAVERSAL_WORDS},
};
use std::{sync::Arc, time::Instant};
use wgpu::BufferUsages as Usage;
use wgpu::util::DeviceExt;

const ORDERED_CAPACITY: u32 = 96 * 1024;
const SUBTREES: usize = 64;
const MAX_RUNS: usize = 36;
const ORDER_WORDS: usize = SUBTREES / 4 + MAX_RUNS;
const HEAD_OFFSET: u64 = 20;

pub(super) struct QuadrantPipelines {
    count: wgpu::ComputePipeline,
    rank: wgpu::ComputePipeline,
    plans: wgpu::Buffer,
    reciprocals: wgpu::Buffer,
    rotations: wgpu::Buffer,
    prepare: wgpu::ComputePipeline,
    composite: wgpu::ComputePipeline,
    finish: wgpu::ComputePipeline,
}

impl QuadrantPipelines {
    fn new(device: &wgpu::Device) -> Self {
        let source = concat!(
            include_str!("fx_map_bins.wgsl"),
            include_str!("fx_map_order.wgsl"),
            include_str!("fx_map_rank.wgsl"),
            include_str!("fx_map_scale.wgsl"),
            include_str!("fx_map_axis.wgsl"),
            include_str!("fx_map_rotation.wgsl"),
            include_str!("fx_map_oblique.wgsl"),
            include_str!("fx_map_shallow.wgsl"),
            include_str!("fx_map_wave.wgsl"),
            include_str!("fx_map_shape.wgsl"),
            include_str!("pixel_math.wgsl"),
            include_str!("fx_map_composite.wgsl"),
            include_str!("fx_map_store.wgsl"),
            include_str!("normalized.wgsl")
        );
        let module =
            device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("FX-Map resident"), source: wgpu::ShaderSource::Wgsl(source.into()) });
        let pipeline = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("FX-Map resident"),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let coefficients = materialcraft_nodes::function::gpu_reciprocal_coefficients().map(|[a, b, c]| [a, b, c, 0]);
        let reciprocals = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("FX-Map scale coefficients"),
            contents: bytemuck::bytes_of(&coefficients),
            usage: Usage::UNIFORM,
        });
        let rotations = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("FX-Map quarter wave coefficients"),
            contents: bytemuck::bytes_of(&materialcraft_nodes::function::gpu_rotation_coefficients()),
            usage: Usage::UNIFORM,
        });
        let plans = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("FX-Map submission plans"),
            contents: bytemuck::cast_slice(ResidentQuadrants::submission_plans().as_flattened()),
            usage: Usage::UNIFORM,
        });
        Self {
            count: pipeline("count_copies"),
            rank: pipeline("rank_copies"),
            plans,
            reciprocals,
            rotations,
            prepare: pipeline("prepare"),
            composite: pipeline("composite"),
            finish: pipeline("finish"),
        }
    }
}

fn bind(device: &wgpu::Device, pipeline: &wgpu::ComputePipeline, entries: &[(u32, &wgpu::Buffer)]) -> wgpu::BindGroup {
    let entries: Vec<_> = entries.iter().map(|&(binding, b)| wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() }).collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("FX-Map resident"), layout: &pipeline.get_bind_group_layout(0), entries: &entries })
}

fn dispatch(encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::ComputePipeline, bindings: &wgpu::BindGroup, groups: [u32; 2]) {
    let mut pass = encoder.begin_compute_pass(&Default::default());
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bindings, &[]);
    pass.dispatch_workgroups(groups[0], groups[1], 1);
}

impl BlurDevice {
    pub(super) fn resident_quadrants(
        &mut self,
        job: &GpuTraversal<'_>,
        params: &ResidentQuadrants,
        maximum: u32,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        let start = Instant::now();
        let depth = u32::try_from(params.levels.len()).ok()?.checked_sub(1)?;
        if !(4..=10).contains(&depth) || job.quadrant_groups == 0 || !job.sampled_images.is_empty() || cancelled() {
            return None;
        }
        let subtrees = 1u32 << (2 * (depth - 3));
        let visits = ((1u32 << (2 * (depth + 1))) - 1) / 3;
        let blocks = subtrees.checked_div(job.quadrant_groups)?;
        let [w, h] = params.size;
        let groups = [w / 8, h / 8];
        let count = job.max_records.checked_sub(1)?;
        if visits as usize > job.visit_limit
            || blocks == 0
            || !subtrees.is_multiple_of(job.quadrant_groups)
            || if params.ordered_copies { depth != 8 || blocks != 1 || count != visits } else { !(1..=44_032).contains(&count) }
            || params.size.iter().any(|side| !(64..=4096).contains(side) || !side.is_power_of_two())
        {
            return None;
        }
        let device = &self.opened.device.clone();
        let limits = device.limits();
        let limit = limits.max_storage_buffer_binding_size.min(limits.max_buffer_size);
        let pixels = u64::from(w) * u64::from(h);
        let records_bytes = u64::from(job.max_records) * size_of::<[u32; TRAVERSAL_WORDS]>() as u64 + job.state_bytes;
        // Reuse a single block of records and up to four periodic copies per stamp.
        // Never publish partial pixels on a tile pool overflow.
        // Stamp in fx_map_bins.wgsl has a 32-byte projection, two bounds,
        // a tint and a copy count. Eight chain heads per 8x8 tile.
        let stamp_slots = if params.ordered_copies { ORDERED_CAPACITY } else { count * 4 };
        let stamp_bytes = u64::from(stamp_slots) * 56;
        let state_bytes = HEAD_OFFSET + pixels / 64 * 8 * 4;
        let link_bytes = (pixels * 2).clamp(512 * 1024, 2 * 1024 * 1024) * 8;
        let constants = bytemuck::cast_slice(&job.constants);
        if limits.max_storage_buffers_per_shader_stage < 4
            || [records_bytes, stamp_bytes, state_bytes, link_bytes, pixels * 4, constants.len() as u64].into_iter().any(|n| n > limit)
        {
            return None;
        }
        let mut settings = [[0u32; 4]; 27];
        settings[0] = [w, h, u32::from(params.tiling[0]) + 2 * u32::from(params.tiling[1]), params.blend];
        settings[1] = [params.background.to_bits(), params.extra.to_bits(), maximum, blocks];
        settings[2] = [params.pattern, params.variation.to_bits(), u32::try_from(params.sample_limit).ok()?, u32::try_from(params.copy_limit).ok()?];
        for (row, level) in settings[3..].iter_mut().zip(&params.levels) {
            *row = level.map(f32::to_bits);
        }
        settings[14][0] = u32::from(params.ordered_copies);
        for (row, axis) in settings[15..26].iter_mut().zip(params.axes) {
            *row = axis.map(f32::to_bits);
        }
        settings[26] = params.shallow_order;
        let traversal = self.traversal.pipeline(device, &job.source, 4, "traverse", || job.source.to_string())?;
        if self.quadrants.is_none() {
            self.quadrants = scoped(device, || Some(QuadrantPipelines::new(device)));
        }
        let buffer = |label, size, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false });
        let upload_settings = |settings: &[[u32; 4]; 27]| initialized_buffer(device, "FX-Map raster parameters", Usage::UNIFORM, bytemuck::bytes_of(settings));
        let (records, state, traverse, links) = scoped(device, || {
            let input = initialized_buffer(device, "FX-Map constants", Usage::STORAGE, constants)?;
            let records = buffer("FX-Map visits", records_bytes, Usage::STORAGE | Usage::COPY_DST);
            let state = buffer("FX-Map tile heads", state_bytes, Usage::STORAGE | Usage::COPY_DST | Usage::COPY_SRC);

            // The common traversal layout reserves the last two bindings for image lookups
            let traverse = bind(device, &traversal, &[(0, &input), (1, &records), (2, &input), (3, &input)]);
            let links = buffer("FX-Map tile links", link_bytes, Usage::STORAGE);
            Some((records, state, traverse, links))
        })?;

        let exponentials = &self.fx_map_pipeline.get_or_insert_with(|| super::fx_map_pipelines::FxMapPipelines::new(device)).exponentials;
        let pipelines = self.quadrants.as_ref()?;
        let (encoder, readback, output) = scoped(device, || {
            let config = upload_settings(&settings)?;
            let order = buffer("FX-Map copy ranks", (ORDER_WORDS * size_of::<[u32; 4]>()) as u64, Usage::STORAGE | Usage::UNIFORM);
            let stamps = buffer("FX-Map aligned stamps", stamp_bytes, Usage::STORAGE);
            let output = buffer("FX-Map accumulator", pixels * 4, Usage::STORAGE | Usage::COPY_SRC | Usage::COPY_DST);
            let readback = buffer("FX-Map budgets", 16, Usage::COPY_DST | Usage::MAP_READ);
            let prepare = bind(
                device,
                &pipelines.prepare,
                &[(0, &config), (1, &records), (2, &state), (3, &stamps), (4, &links), (8, &pipelines.reciprocals), (9, &order), (12, &pipelines.rotations)],
            );
            let composite = bind(device, &pipelines.composite, &[(0, &config), (2, &state), (3, &stamps), (4, &links), (5, &output), (6, exponentials)]);
            let finish = bind(device, &pipelines.finish, &[(0, &config), (5, &output), (7, &self.normalized)]);
            let mut encoder = device.create_command_encoder(&Default::default());
            if params.ordered_copies {
                // Reuse the tile heads for subtree counts until the submission order is ready.
                let count = bind(device, &pipelines.count, &[(0, &config), (1, &records), (2, &state), (4, &links), (12, &pipelines.rotations)]);
                let rank = bind(device, &pipelines.rank, &[(0, &config), (2, &state), (10, &pipelines.plans), (11, &order)]);
                encoder.clear_buffer(&records, 0, None);
                encoder.clear_buffer(&state, 0, None);
                dispatch(&mut encoder, &traversal, &traverse, [job.quadrant_groups, 1]);
                dispatch(&mut encoder, &pipelines.count, &count, [SUBTREES as u32, 1]);
                dispatch(&mut encoder, &pipelines.rank, &rank, [1, 1]);
            }
            for _ in 0..blocks {
                if cancelled() {
                    return None;
                }
                // Reset the traversal header, link allocator and heads. Keep the
                // subtree cursor and the four status words across all blocks.
                encoder.clear_buffer(&state, 16, None);
                if !params.ordered_copies {
                    encoder.clear_buffer(&records, 0, Some(64));
                    dispatch(&mut encoder, &traversal, &traverse, [job.quadrant_groups, 1]);
                }
                dispatch(&mut encoder, &pipelines.prepare, &prepare, [count.div_ceil(64), 1]);
                dispatch(&mut encoder, &pipelines.composite, &composite, groups);
            }
            dispatch(&mut encoder, &pipelines.finish, &finish, groups);
            encoder.copy_buffer_to_buffer(&state, 0, &readback, 0, 16);
            Some((encoder, readback, output))
        })?;
        let encoded = start.elapsed();
        self.read_checked(encoder, &readback, cancelled, |bytes| {
            let &[failed, copies, samples, completed] = bytemuck::try_from_bytes::<[u32; 4]>(bytes).ok()?;
            (failed == 0 && u64::from(copies) <= params.copy_limit && u64::from(samples) <= params.sample_limit && completed == blocks).then_some(())
        })?;
        let stats = BlurExecution {
            adapter: self.name.clone(),
            dispatches: blocks * 3 + 1 + 2 * u32::from(params.ordered_copies),
            input_upload_bytes: (constants.len() + size_of_val(&settings)) as u64,
            reused_input_bytes: 0,
            device_copy_bytes: 0,
            readback_bytes: 16,
            window_uploads: 0,
            setup_ms: 0.0,
            encode_ms: encoded.as_secs_f64() * 1000.0,
            submit_to_host_ms: (start.elapsed() - encoded).as_secs_f64() * 1000.0,
            device_pass_ms: None,
        };
        let plane = self.device_plane(output, params.size, Kind::Gray);
        let plane: Arc<dyn MaterialPlane> = if maximum <= 16 {
            Arc::new(FxMapFloatPlane { stored: plane, size: params.size, kind: Kind::Gray, magnitude_bound: f64::INFINITY })
        } else {
            plane
        };
        Some((plane, stats))
    }
}
