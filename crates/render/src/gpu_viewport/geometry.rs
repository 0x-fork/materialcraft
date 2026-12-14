use std::sync::{Arc, Weak};

use wgpu::util::DeviceExt;

use crate::Scene;

pub(super) struct Geometry {
    scene: Weak<Scene>,
    pub nodes: wgpu::Buffer,
    pub vertices: wgpu::Buffer,
    pub triangles: wgpu::Buffer,
    pub node_count: u32,
}

/// The vertex's RGB color as red + 256 green + 65536 blue in 8 bits each, a whole number a float holds exactly; white
/// when the mesh has no colors
fn vertex_color(mesh: &materialcraft_geom::Mesh, index: usize) -> f32 {
    let Some(color) = mesh.colors.get(index).filter(|_| mesh.colors.len() == mesh.positions.len()) else { return 16_777_215.0 };
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    (byte(color.x) | (byte(color.y) << 8) | (byte(color.z) << 16)) as f32
}

/// Bits of a triangle's fourth word that hold its index; must match PRIMITIVE_BITS in rays.wgsl
const PRIMITIVE_BITS: u32 = 22;
const PRIMITIVE_MASK: u32 = (1 << PRIMITIVE_BITS) - 1;
/// The last material group the remaining bits can name; later groups share it
const MAX_GROUP: usize = (1 << (32 - PRIMITIVE_BITS)) - 1;

impl Geometry {
    pub fn matches(&self, scene: &Arc<Scene>) -> bool {
        self.scene.ptr_eq(&Arc::downgrade(scene))
    }

    pub fn new(device: &wgpu::Device, scene: &Arc<Scene>) -> Option<Self> {
        let mesh = &scene.mesh;
        let positions = &mesh.positions;
        let order = scene.bvh.triangle_order();
        if order.is_empty() || [mesh.normals.len(), mesh.tangents.len(), mesh.uvs.len()].iter().any(|&count| count != positions.len()) {
            return None;
        }

        let mut nodes: Vec<[[u32; 4]; 3]> = scene
            .bvh
            .depth_first_nodes()
            .into_iter()
            .map(|(lo, hi, range, escape)| {
                let row = |v: materialcraft_geom::glam::Vec3| v.extend(0.0).to_array().map(f32::to_bits);
                [row(lo), row(hi), [range.start, range.end, escape, 0]]
            })
            .collect();
        mark_nearer_first(&mut nodes);
        let vertices: Vec<[[f32; 4]; 4]> = positions
            .iter()
            .enumerate()
            .map(|(index, position)| {
                [
                    position.extend(0.0).to_array(),
                    mesh.normals[index].extend(0.0).to_array(),
                    mesh.tangents[index].to_array(),
                    // The vertex color packed in one number (white without colors), for the diagnostic mode
                    [mesh.uvs[index].x, mesh.uvs[index].y, vertex_color(mesh, index), 0.0],
                ]
            })
            .collect();
        // Each triangle's material group, read once from the mesh's ranges; the first range that holds it wins, as in
        // Mesh::material_of
        let mut groups = vec![0_u32; mesh.triangle_count()];
        for part in mesh.submeshes.iter().rev() {
            let first = (part.start / 3) as usize;
            let end = ((part.start.saturating_add(part.count)) / 3) as usize;
            if let Some(triangles) = groups.get_mut(first..end.min(mesh.triangle_count())) {
                triangles.fill(part.material.min(MAX_GROUP) as u32);
            }
        }
        let triangles: Option<Vec<[u32; 4]>> = order
            .iter()
            .map(|&index| {
                let [a, b, c] = mesh.tri(index as usize)?;
                // The triangle's index as the mesh stores it (the diagnostic mode's colors per triangle) in the low
                // PRIMITIVE_BITS, its material group (which material paints it) above
                let group = groups.get(index as usize).copied().unwrap_or(0);
                Some([u32::try_from(a).ok()?, u32::try_from(b).ok()?, u32::try_from(c).ok()?, (index & PRIMITIVE_MASK) | (group << PRIMITIVE_BITS)])
            })
            .collect();
        let triangles = triangles?;
        let storage = |label, contents: &[u8]| {
            let limits = device.limits();
            if contents.len() as u64 > crate::compute::ordinary_limit(&limits) {
                return None;
            }

            Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage: wgpu::BufferUsages::STORAGE }))
        };
        Some(Self {
            scene: Arc::downgrade(scene),
            nodes: storage("Viewport BVH", bytemuck::cast_slice(&nodes))?,
            vertices: storage("Viewport vertices", bytemuck::cast_slice(&vertices))?,
            triangles: storage("Viewport triangles", bytemuck::cast_slice(&triangles))?,
            node_count: u32::try_from(nodes.len()).ok()?,
        })
    }
}

/// The shader walks the tree nearer child first when its held boxes cover the deepest path: the
/// root's last word says so
fn mark_nearer_first(nodes: &mut [[[u32; 4]; 3]]) {
    let fits = deepest(nodes) <= HELD;
    if let Some(root) = nodes.first_mut() {
        root[2][3] = u32::from(fits);
    }
}

/// Boxes the shader's nearer-first walk can hold back (`HELD` in `rays.wgsl`)
const HELD: usize = 48;

/// The most inner boxes on any path from the root of depth-first `nodes`: `[lo, hi, [first,
/// end, after subtree, _]]`, where an inner box has no triangles and its children are the next
/// box and the box after that one's subtree
fn deepest(nodes: &[[[u32; 4]; 3]]) -> usize {
    let mut depth = vec![0usize; nodes.len()];
    let mut deepest = 0;
    for (index, node) in nodes.iter().enumerate() {
        let [first, end, _, _] = node[2];
        if first < end {
            continue;
        }
        let below = depth[index] + 1;
        deepest = deepest.max(below);
        let left = index + 1;
        for child in [Some(left), nodes.get(left).map(|node| node[2][2] as usize)].into_iter().flatten() {
            if let Some(slot) = depth.get_mut(child) {
                *slot = below;
            }
        }
    }
    deepest
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Depth-first nodes of a tree whose left side has `inner` boxes one below the other, each
    /// with a one-triangle box on its right
    fn chain(inner: usize) -> Vec<[[u32; 4]; 3]> {
        fn push(nodes: &mut Vec<[[u32; 4]; 3]>, inner: usize) {
            let at = nodes.len();
            nodes.push([[0; 4], [0; 4], [0, u32::from(inner == 0), 0, 0]]);
            if inner > 0 {
                push(nodes, inner - 1);
                push(nodes, 0);
            }
            nodes[at][2][2] = nodes.len() as u32;
        }

        let mut nodes = Vec::new();
        push(&mut nodes, inner);
        nodes
    }

    #[test]
    fn only_a_tree_the_held_boxes_cover_takes_the_nearer_first_walk() {
        for (inner, nearer_first) in [(HELD, 1), (HELD + 1, 0)] {
            let mut nodes = chain(inner);
            mark_nearer_first(&mut nodes);
            assert_eq!(nodes[0][2][3], nearer_first, "{inner} inner boxes deep");
        }
    }
}
