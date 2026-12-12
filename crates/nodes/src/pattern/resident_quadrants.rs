use materialcraft_core::{PatternGraph, PatternNodeKind, Value};

use super::{raster, shape, tile_runs::UNIT_WINDOW};
use crate::{
    CookContext,
    function::{flush_subnormal, pixel_divide},
};

/// Raster constants for a complete quadrant tree composited in traversal order.
pub struct ResidentQuadrants {
    pub size: [u32; 2],
    pub background: f32,
    pub tiling: [bool; 2],
    pub blend: u32,
    pub pattern: u32,
    pub variation: f32,
    pub extra: f32,
    pub sample_limit: u64,
    pub copy_limit: u64,
    /// Horizontal and vertical coordinate scales, depth opacity and padding, indexed by visit depth.
    pub levels: Vec<[f32; 4]>,
}

pub(super) fn parameters(context: &CookContext<'_>, graph: &PatternGraph, depth: u32) -> Option<ResidentQuadrants> {
    const RESIDENT_SIDE: std::ops::RangeInclusive<u32> = 64..=4096;
    const FIRST_DRAW_DEPTH: u32 = 7;
    const MAX_TREE_DEPTH: u32 = 10;

    let size = [context.w, context.h];
    if !(FIRST_DRAW_DEPTH..=MAX_TREE_DEPTH).contains(&depth)
        || size.iter().any(|side| !side.is_power_of_two() || !RESIDENT_SIDE.contains(side))
        || context.b("color_mode")
        || context.b("cull_outside")
        || context.inputs.iter().any(Option::is_some)
        || context.v4("render_region") != UNIT_WINDOW
        || context.v4("tiling_region") != UNIT_WINDOW
    {
        return None;
    }

    let [red, green, blue, _] = context.v4("background");
    let background = flush_subnormal((red + green + blue) / 3.0);
    let opacity = context.value("opacity")?.as_f32()?;
    if !background.is_finite() || !opacity.is_finite() {
        return None;
    }

    // One definition per level guarantees at least 4^7 emitted draws whenever any level draws
    let mut id = graph.root?;
    let mut drawing = None;
    let mut scales = [[0.0; 2]; 11];
    for level in 0..=depth {
        let node = graph.nodes.iter().find(|node| node.id == id)?;
        if node.kind != PatternNodeKind::Quadrant {
            return None;
        }

        if level < depth {
            id = node.children.first().copied().flatten()?;
            if node.children.as_slice() != [Some(id); 4] {
                return None;
            }
        } else if node.children.iter().any(Option::is_some) {
            return None;
        }

        let literal = |name| node.parameters.get(name).map_or(Some(0), Value::as_i32);
        let pattern = literal("patterntype")?;
        if pattern == 0 {
            continue;
        }

        let mode = literal("blendingmode")?;
        let scalar = |name| node.parameters.get(name).map_or(Some(0.0), Value::as_f32);
        let variation = scalar("patternsuppl")?;
        let size = match node.parameters.get("patternsize") {
            Some(Value::Float2(size)) => *size,
            None => [1.0; 2],
            _ => return None,
        };
        // Integral authored widths give exact binary radii at each subdivision.
        // Each stamp covers less than one half-window, including wrapped copies.
        let key = (pattern, mode, variation.to_bits());
        if level < FIRST_DRAW_DEPTH
            || !(2..=16).contains(&pattern)
            || size.iter().any(|side| !(1.0..=10.0).contains(side) || side.fract() != 0.0)
            || scalar("patternrotation")? != 0.0
            || !variation.is_finite()
            || !(0..=2).contains(&mode)
            || *drawing.get_or_insert(key) != key
        {
            return None;
        }
        let extent = 1.0 / (1u32 << level) as f32;
        scales[level as usize] = size.map(|side| pixel_divide(2.0, side * extent));
    }

    // A four-way root rules out a fork and maximum blends never reorder.
    // For additive trees the first depth-nine visit rules out both mixed and underfilled runs at depth ten.
    let (pattern, mode, bits) = drawing?;
    let variation = f32::from_bits(bits);
    let extra = if pattern == 11 { shape::wave_cycles(variation) } else { shape::inverse_width(pattern, variation) };
    // A hard half-bell needs exact positive-u spans from the general rasterizer.
    if mode == 0 && depth != MAX_TREE_DEPTH || !extra.is_finite() || pattern == 12 && extra == 0.0 {
        return None;
    }

    let weights = raster::depth_opacities(context.f("roughness"), depth, opacity).ok()?;
    let mut levels = Vec::with_capacity(weights.len());
    for (weight, [x, y]) in weights.into_iter().zip(scales) {
        if !weight.is_finite() {
            return None;
        }
        levels.push([x, y, flush_subnormal(weight), 0.0]);
    }

    let (sample_limit, copy_limit) = raster::limits(size[0], size[1]);
    Some(ResidentQuadrants {
        size,
        background,
        tiling: context.tiling_axes(),
        blend: mode as u32,
        pattern: pattern as u32,
        variation,
        extra,
        sample_limit,
        copy_limit,
        levels,
    })
}
