//! The 3D view's relief raised on the device. The subdivided mesh, its spots and its tree's
//! layout go to the device once per relief mesh ([`Topology`]). A height edit then reduces the
//! resident height, raises and shades the vertices and refits the tree there, and only the
//! raised bounds come back. The viewport draws the result without an upload; the host gets the
//! raised mesh only when it asks ([`OnDevice::host`]).

use std::sync::{Arc, OnceLock, PoisonError};

use craft_texture::{Image, Kind, Limits};
use materialcraft_geom::Bvh;
use materialcraft_geom::glam::Vec3;
use materialcraft_nodes::atomic::MaterialImage;
use wgpu::util::DeviceExt;

use super::geometry::{node_rows, triangle_rows, vertex_rows};
use crate::compute::material_device::{read_submitted, reduced_gray_on_device};
use crate::relief_mesh::ReliefMesh;
use crate::{Displacement, Relief, Scene};

/// Must match WORKGROUP in relief.wgsl
const WORKGROUP: u32 = 64;
/// Bindings 2 to 9 of relief.wgsl
const STORAGE_BINDINGS: u32 = 8;
/// Bytes of one level's range in the level buffer (`level` in relief.wgsl)
const LEVEL_BYTES: u64 = 16;
/// The raised bounds: three lowest and three highest order keys, padded to the copy alignment
const BOUNDS_BYTES: u64 = 32;
const SIGN: u32 = 0x8000_0000;

#[cfg(test)]
thread_local! {
    /// Bytes read back from the device by reliefs raised on this thread
    pub(super) static READ_BACK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// What [`Scene::with_changing_height`] raises a host copy of the relief from
pub(crate) struct Recipe {
    pub base: Arc<Scene>,
    pub uses_normal_map: bool,
    pub relief: Relief,
    pub repeats: [f32; 2],
    pub max_triangles: usize,
}

/// A relief raised on the device: the buffers the viewport draws it from, and the reduced
/// height it was raised by, from which the host copy is raised on request
pub(crate) struct OnDevice {
    pub(super) device: wgpu::Device,
    queue: wgpu::Queue,
    health: crate::DeviceHealth,
    pub(super) nodes: wgpu::Buffer,
    pub(super) vertices: wgpu::Buffer,
    pub(super) triangles: wgpu::Buffer,
    pub(super) node_count: u32,
    height: wgpu::Buffer,
    height_size: [u32; 2],
    recipe: Recipe,
    host: OnceLock<Option<Arc<Scene>>>,
}

impl OnDevice {
    /// The relief raised on the host from the same reduced height, as the host path raises it;
    /// built on the first call
    pub(crate) fn host(&self) -> Option<Arc<Scene>> {
        self.host
            .get_or_init(|| {
                let height = self.read_height()?;
                let Recipe { base, uses_normal_map, relief, repeats, max_triangles } = &self.recipe;
                base.with_changing_height(&height, *uses_normal_map, *relief, *repeats, *max_triangles).map(Arc::new)
            })
            .clone()
    }

    /// [`OnDevice::host`] without waiting: `None` until the first call has finished, then what it gave
    pub(crate) fn built_host(&self) -> Option<Option<Arc<Scene>>> {
        self.host.get().cloned()
    }

    fn read_height(&self) -> Option<Image> {
        let bytes = self.height.size();
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Relief height readback"),
            size: bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.height, 0, &readback, 0, bytes);
        let submission = self.queue.submit([encoder.finish()]);

        #[cfg(test)]
        READ_BACK.with(|read| read.set(read.get() + bytes));
        let [width, height] = self.height_size;
        read_submitted(
            &self.device,
            &self.health,
            submission,
            &readback,
            || false,
            |texels| Image::from_data(width, height, Kind::Gray, bytemuck::try_cast_slice::<_, f32>(texels).ok()?.to_vec(), &Limits::default()).ok(),
        )
    }
}

/// The parts of a relief mesh that do not depend on the height, on one device
pub(crate) struct Topology {
    device: wgpu::Device,
    /// The spot tables, each triangle's corners in mesh order and the inner nodes by level (see `Params` in relief.wgsl)
    tables: wgpu::Buffer,
    /// The unraised vertices as the viewport reads them
    base: wgpu::Buffer,
    /// The triangles in the tree's order as the viewport reads them
    triangles: wgpu::Buffer,
    /// The tree's nodes as the viewport reads them, with the unraised boxes
    nodes: wgpu::Buffer,
    /// Each level's range of inner nodes, deepest first, one per `level_stride` bytes
    levels: wgpu::Buffer,
    level_counts: Vec<u32>,
    level_stride: u64,
    /// Vertices, spots, triangles and nodes
    counts: [u32; 4],
    /// Where the spot tables start (`Params::spots` in relief.wgsl)
    spots: [u32; 4],
    /// Where the face tables start (`Params::faces` in relief.wgsl)
    faces: [u32; 4],
    /// The tree over the unraised mesh, whose layout the device refits
    unraised: Arc<Bvh>,
}

impl Topology {
    /// The relief mesh's topology on `device`, kept for the next height edit
    fn of(relief: &ReliefMesh, device: &wgpu::Device) -> Option<Arc<Topology>> {
        let mut kept = relief.on_device.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(topology) = kept.as_ref().filter(|topology| topology.device == *device) {
            return Some(topology.clone());
        }

        // Release another device's copy before uploading this one
        *kept = None;
        let topology = Arc::new(Topology::new(relief, device)?);
        *kept = Some(topology.clone());
        Some(topology)
    }

    fn new(relief: &ReliefMesh, device: &wgpu::Device) -> Option<Topology> {
        let mesh = &relief.mesh;
        let vertex_count = mesh.positions.len();
        let triangle_corners = mesh.indices.as_chunks::<3>().0;
        if triangle_corners.is_empty()
            || [mesh.normals.len(), mesh.tangents.len(), mesh.uvs.len()].iter().any(|&count| count != vertex_count)
            || triangle_corners.as_flattened().iter().any(|&index| index as usize >= vertex_count)
        {
            return None;
        }

        let unraised = relief.layout().refit(mesh).unwrap_or_else(|| Bvh::new(mesh));
        let nodes = node_rows(&unraised);
        let levels = inner_levels(&nodes);

        let mut tables = Vec::new();
        let spots = [
            append(&mut tables, relief.spot_of.iter().copied())?,
            append(&mut tables, relief.sampler_starts.iter().copied())?,
            append(&mut tables, relief.samplers.iter().copied())?,
            append(&mut tables, relief.directions.iter().flat_map(|d| [d.x.to_bits(), d.y.to_bits(), d.z.to_bits(), 0]))?,
        ];
        let faces = [
            append(&mut tables, relief.corner_starts.iter().copied())?,
            append(&mut tables, relief.corners.iter().copied())?,
            append(&mut tables, triangle_corners.as_flattened().iter().copied())?,
            append(&mut tables, levels.iter().flatten().copied())?,
        ];
        let counts = [vertex_count, relief.directions.len(), triangle_corners.len(), nodes.len()].map(u32::try_from);
        let counts = [counts[0].ok()?, counts[1].ok()?, counts[2].ok()?, counts[3].ok()?];

        // Each level's first inner node in the level table and its count; a tree of one leaf gets one empty range
        let limits = device.limits();
        let level_stride = u64::from(limits.min_uniform_buffer_offset_alignment).max(LEVEL_BYTES);
        let level_counts: Vec<u32> = levels.iter().map(|level| level.len() as u32).collect();
        let mut level_rows = vec![0u8; (level_stride * level_counts.len().max(1) as u64) as usize];
        let mut first = 0u32;
        for (index, &count) in level_counts.iter().enumerate() {
            let at = index * level_stride as usize;
            level_rows[at..at + 8].copy_from_slice(bytemuck::bytes_of(&[first, count]));
            first += count;
        }

        let topology = Topology {
            device: device.clone(),
            tables: buffer(device, "Relief tables", bytemuck::cast_slice(&tables), wgpu::BufferUsages::STORAGE)?,
            base: buffer(device, "Relief unraised vertices", bytemuck::cast_slice(&vertex_rows(mesh)), wgpu::BufferUsages::STORAGE)?,
            triangles: buffer(
                device,
                "Viewport triangles",
                bytemuck::cast_slice(&triangle_rows(mesh, unraised.triangle_order())?),
                wgpu::BufferUsages::STORAGE,
            )?,
            nodes: buffer(device, "Relief unraised tree", bytemuck::cast_slice(&nodes), wgpu::BufferUsages::COPY_SRC)?,
            levels: buffer(device, "Relief tree levels", &level_rows, wgpu::BufferUsages::UNIFORM)?,
            level_counts,
            level_stride,
            counts,
            spots,
            faces,
            unraised: Arc::new(unraised),
        };

        #[cfg(test)]
        super::geometry::UPLOADED.with(|uploaded| {
            let buffers = [&topology.tables, &topology.base, &topology.triangles, &topology.nodes, &topology.levels];
            uploaded.set(uploaded.get() + buffers.into_iter().map(wgpu::Buffer::size).sum::<u64>());
        });
        Some(topology)
    }
}

/// Append `items` to `tables`; where they start
fn append(tables: &mut Vec<u32>, items: impl IntoIterator<Item = u32>) -> Option<u32> {
    let at = u32::try_from(tables.len()).ok()?;
    tables.extend(items);
    u32::try_from(tables.len()).ok().map(|_| at)
}

/// A buffer holding `contents`, or `None` when the device cannot bind one that large
fn buffer(device: &wgpu::Device, label: &'static str, contents: &[u8], usage: wgpu::BufferUsages) -> Option<wgpu::Buffer> {
    (!contents.is_empty() && contents.len() as u64 <= crate::compute::ordinary_limit(&device.limits()))
        .then(|| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage }))
}

/// An empty buffer of `size` bytes, or `None` when the device cannot bind one that large
fn empty(device: &wgpu::Device, label: &'static str, size: u64, usage: wgpu::BufferUsages) -> Option<wgpu::Buffer> {
    (size > 0 && size <= crate::compute::ordinary_limit(&device.limits()))
        .then(|| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false }))
}

/// The inner nodes of depth-first `nodes` by depth, deepest first: an inner node's children lie
/// one level deeper, so fitting the levels in this order fits every child before its parent
fn inner_levels(nodes: &[[[u32; 4]; 3]]) -> Vec<Vec<u32>> {
    let mut levels: Vec<Vec<u32>> = Vec::new();
    // Where each open inner node's subtree ends
    let mut ends: Vec<u32> = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        while ends.last() == Some(&(index as u32)) {
            ends.pop();
        }

        let [first, end, escape, _] = node[2];
        if first == end {
            if levels.len() <= ends.len() {
                levels.resize_with(ends.len() + 1, Vec::new);
            }
            levels[ends.len()].push(index as u32);
            ends.push(escape);
        }
    }

    levels.reverse();
    levels
}

/// The compute pipelines of relief.wgsl, all on one bind group layout, compiled once per device
/// and kept with the device's planes
pub(crate) struct Pipelines {
    layout: wgpu::BindGroupLayout,
    spot_offsets: wgpu::ComputePipeline,
    raise_vertices: wgpu::ComputePipeline,
    face_normals: wgpu::ComputePipeline,
    spot_normals: wgpu::ComputePipeline,
    vertex_normals: wgpu::ComputePipeline,
    fit_leaves: wgpu::ComputePipeline,
    fit_inner: wgpu::ComputePipeline,
}

impl Pipelines {
    fn new(device: &wgpu::Device) -> Pipelines {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("3D view relief"),
            source: wgpu::ShaderSource::Wgsl(include_str!("relief.wgsl").into()),
        });

        // The parameters, the level range, four read-only tables and four written buffers
        let entries: Vec<wgpu::BindGroupLayoutEntry> = (0..10)
            .map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: match binding {
                        0 | 1 => wgpu::BufferBindingType::Uniform,
                        _ => wgpu::BufferBindingType::Storage { read_only: binding < 6 },
                    },
                    has_dynamic_offset: binding == 1,
                    min_binding_size: None,
                },
                count: None,
            })
            .collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("3D view relief"), entries: &entries });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("3D view relief"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry_point| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };

        Pipelines {
            spot_offsets: pipeline("spot_offsets"),
            raise_vertices: pipeline("raise_vertices"),
            face_normals: pipeline("face_normals"),
            spot_normals: pipeline("spot_normals"),
            vertex_normals: pipeline("vertex_normals"),
            fit_leaves: pipeline("fit_leaves"),
            fit_inner: pipeline("fit_inner"),
            layout,
        }
    }
}

/// Workgroups for `items` invocations: one row, or rows of the most one row can hold
fn workgroups(items: u32, limit: u32) -> Option<[u32; 2]> {
    let groups = items.div_ceil(WORKGROUP);
    let across = groups.min(limit).max(1);
    let rows = groups.div_ceil(across);
    (rows <= limit).then_some([across, rows])
}

/// `relief`'s mesh raised by `height` as [`ReliefMesh::raise`] raises it, with its tree refitted
/// as [`ReliefMesh::tree`] refits it, all on the height's device. Returns the raised relief, its
/// bounds and the unraised tree; `None` where the device cannot (the height is not resident, its
/// reduction would differ from the host's, the device lacks the bindings or the mesh is too large)
pub(crate) fn raise(relief: &ReliefMesh, height: &MaterialImage, displacement: &Displacement, recipe: Recipe) -> Option<(OnDevice, (Vec3, Vec3), Arc<Bvh>)> {
    let reduced = reduced_gray_on_device(height, crate::RELIEF_HEIGHT_SIDE)?;
    let device = reduced.device;
    let limits = device.limits();
    if limits.max_storage_buffers_per_shader_stage < STORAGE_BINDINGS || limits.max_dynamic_uniform_buffers_per_pipeline_layout < 1 {
        return None;
    }

    let topology = Topology::of(relief, &device)?;
    let [vertex_count, spot_count, triangle_count, node_count] = topology.counts;
    let dimension = limits.max_compute_workgroups_per_dimension;
    if topology.counts.iter().chain(&topology.level_counts).any(|&items| workgroups(items, dimension).is_none()) || !reduced.health.is_ok() {
        return None;
    }

    // The same sanitized inputs as ReliefMesh::raise
    let level = if displacement.level.is_finite() { displacement.level.clamp(0.0, 1.0) } else { 0.0 };
    let depth = if displacement.depth.is_finite() { displacement.depth } else { 0.0 };
    let repeats = displacement.repeats.map(|repeats| if repeats.is_finite() { repeats.max(0.01) } else { 1.0 });
    let shade = displacement.shade_relief;

    // Spot offsets, then with the raised surface's normals the face normals and the spot normals
    let faces_at = spot_count.checked_add(triangle_count)?;
    let scratch_rows = if shade { faces_at.checked_add(spot_count)? } else { spot_count };
    let params: [[u32; 4]; 6] = [
        topology.counts,
        topology.spots,
        topology.faces,
        [0, spot_count, faces_at, 0],
        [reduced.size[0], reduced.size[1], 0, 0],
        [depth, level, repeats[0], repeats[1]].map(f32::to_bits),
    ];

    let usage = wgpu::BufferUsages::STORAGE;
    let params = buffer(&device, "Relief parameters", bytemuck::cast_slice(&params), wgpu::BufferUsages::UNIFORM)?;
    let scratch = empty(&device, "Relief scratch", u64::from(scratch_rows) * size_of::<[f32; 4]>() as u64, usage)?;
    let vertices = empty(&device, "Raised relief vertices", u64::from(vertex_count) * size_of::<[[f32; 4]; 4]>() as u64, usage | wgpu::BufferUsages::COPY_SRC)?;
    let nodes = empty(&device, "Raised relief tree", topology.nodes.size(), usage | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC)?;
    let bounds = empty(&device, "Raised relief bounds", BOUNDS_BYTES, usage | wgpu::BufferUsages::COPY_SRC)?;
    let bounds_read = empty(&device, "Raised relief bounds readback", BOUNDS_BYTES, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST)?;

    let level_range = wgpu::BufferBinding { buffer: &topology.levels, offset: 0, size: wgpu::BufferSize::new(LEVEL_BYTES) };
    let resources = [
        params.as_entire_binding(),
        wgpu::BindingResource::Buffer(level_range),
        topology.tables.as_entire_binding(),
        topology.base.as_entire_binding(),
        reduced.texels.as_entire_binding(),
        topology.triangles.as_entire_binding(),
        scratch.as_entire_binding(),
        vertices.as_entire_binding(),
        nodes.as_entire_binding(),
        bounds.as_entire_binding(),
    ];
    let entries: Vec<_> = resources.into_iter().enumerate().map(|(binding, resource)| wgpu::BindGroupEntry { binding: binding as u32, resource }).collect();
    let pipelines = reduced.pipelines.get_or_init(|| Pipelines::new(&device));
    let binding = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("3D view relief"), layout: &pipelines.layout, entries: &entries });

    let mut encoder = reduced.encoder;
    encoder.copy_buffer_to_buffer(&topology.nodes, 0, &nodes, 0, topology.nodes.size());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        let mut dispatch = |pipeline: &wgpu::ComputePipeline, items: u32, range: usize| {
            let Some([across, rows]) = workgroups(items, dimension).filter(|_| items > 0) else { return };
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &binding, &[(range as u64 * topology.level_stride) as u32]);
            pass.dispatch_workgroups(across, rows, 1);
        };

        // Each dispatch reads what the one before it wrote
        dispatch(&pipelines.spot_offsets, spot_count, 0);
        dispatch(&pipelines.raise_vertices, vertex_count, 0);
        if shade {
            dispatch(&pipelines.face_normals, triangle_count, 0);
            dispatch(&pipelines.spot_normals, spot_count, 0);
            dispatch(&pipelines.vertex_normals, vertex_count, 0);
        }
        dispatch(&pipelines.fit_leaves, node_count, 0);
        for (range, &count) in topology.level_counts.iter().enumerate() {
            dispatch(&pipelines.fit_inner, count, range);
        }
    }
    encoder.copy_buffer_to_buffer(&bounds, 0, &bounds_read, 0, BOUNDS_BYTES);
    let submission = reduced.queue.submit([encoder.finish()]);

    #[cfg(test)]
    READ_BACK.with(|read| read.set(read.get() + BOUNDS_BYTES));
    let keys: [u32; 6] = read_submitted(
        &device,
        &reduced.health,
        submission,
        &bounds_read,
        || false,
        |bytes| bytemuck::try_cast_slice::<_, u32>(bytes).ok()?.get(..6)?.try_into().ok(),
    )?;

    // The lowest corner was kept as the keys' complements
    let value = |key: u32| f32::from_bits(if key & SIGN != 0 { key & !SIGN } else { !key });
    let lo = Vec3::new(value(!keys[0]), value(!keys[1]), value(!keys[2]));
    let hi = Vec3::new(value(keys[3]), value(keys[4]), value(keys[5]));

    let raised = OnDevice {
        device: device.clone(),
        queue: reduced.queue,
        health: reduced.health,
        nodes,
        vertices,
        triangles: topology.triangles.clone(),
        node_count,
        height: reduced.texels,
        height_size: reduced.size,
        recipe,
        host: OnceLock::new(),
    };
    Some((raised, (lo, hi), topology.unraised.clone()))
}

#[cfg(test)]
mod tests;
