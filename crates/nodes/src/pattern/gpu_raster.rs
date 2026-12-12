use std::sync::{Arc, atomic::AtomicBool};

use super::{coordinates::PixelPlanes, pattern_stamp::PatternStamp, shape};
use crate::atomic::{BlurExecution, BlurExecutor, MaterialImage, MaterialInput, MaterialPlane};
use craft_texture::Kind;
use materialcraft_core::OutputFormat;

pub const TILE_SIDE: u32 = 8;

/// Procedural and image stamps and the ordered stamp indices for each tile.
pub struct GpuRaster<'a> {
    pub size: [u32; 2],
    pub kind: Kind,
    pub background: [f32; 4],
    pub source: Option<MaterialInput<'a>>,
    pub images: Vec<Option<MaterialInput<'a>>>,
    pub input_formats: Vec<OutputFormat>,
    pub resize_format: OutputFormat,
    pub tiling: [bool; 2],
    pub stamps: Vec<[u32; 64]>,
    pub tiles: Vec<u32>,
}

impl<'a> GpuRaster<'a> {
    /// Use the same stored resize levels as an FX-Map background without drawing any stamps.
    pub(crate) fn background_only(
        input: MaterialInput<'a>,
        source_format: OutputFormat,
        size: [u32; 2],
        resize_format: OutputFormat,
        tiling: [bool; 2],
    ) -> Self {
        let [w, h] = size.map(|n| n.div_ceil(TILE_SIDE));
        let offset = w * h + 1;
        Self {
            size,
            kind: input.kind(),
            background: [0.0; 4],
            source: Some(input),
            images: Vec::new(),
            input_formats: vec![source_format],
            resize_format,
            tiling,
            stamps: Vec::new(),
            tiles: vec![offset; offset as usize],
        }
    }
}

pub(super) struct RasterPlan<'a> {
    pub batch: GpuRaster<'a>,
    tiles: Vec<Vec<u32>>,
    half_bell_spans: Vec<u32>,
    tile_columns: u32,
    executor: &'a dyn BlurExecutor,
    previous: Option<MaterialImage>,
    execution: Option<BlurExecution>,
    index_count: usize,
    pub cancel: Option<&'a AtomicBool>,
}

impl<'a> RasterPlan<'a> {
    pub fn new(batch: GpuRaster<'a>, executor: &'a dyn BlurExecutor, cancel: Option<&'a AtomicBool>) -> Self {
        let [columns, rows] = batch.size.map(|side| side.div_ceil(TILE_SIDE));
        Self {
            batch,
            tiles: vec![Vec::new(); (columns * rows) as usize],
            half_bell_spans: Vec::new(),
            tile_columns: columns,
            executor,
            previous: None,
            execution: None,
            index_count: 0,
            cancel,
        }
    }

    pub fn add(
        &mut self,
        [[left, right], [top, bottom]]: [[u32; 2]; 2],
        planes: &PixelPlanes,
        stamp: &PatternStamp,
        tint: [f32; 4],
        filtering: i32,
    ) -> Option<()> {
        // Keep the ordered metadata bounded even for deep trees. Flush between
        // copies, never inside a copy, and retain the full-precision device plane.
        if self.batch.stamps.len() >= 65_536 || self.index_count + self.half_bell_spans.len() >= 4_194_304 {
            let plane = self.submit(OutputFormat::F32)?;
            self.previous = Some(MaterialImage::new(self.batch.size, self.batch.kind, OutputFormat::F32, plane, || None));
        }
        let [[x_step, x_row, x_base], [y_step, y_row, y_base]] = planes.affine([left, top]);
        if [x_step, x_row, x_base, y_step, y_row, y_base].into_iter().any(|term| !term.is_finite()) {
            return None;
        }
        let coordinates = planes.gpu_terms();
        if coordinates.iter().flatten().any(|term| !term.is_finite()) {
            return None;
        }
        let fixed_coordinates = planes.gpu_fixed(self.batch.size);
        // Image filters need exact tap boundaries even when the float rasterizer could approximate a shape
        if stamp.pattern >= 256 && fixed_coordinates.is_none() {
            return None;
        }
        let variation = stamp.variation;
        let extra = match stamp.pattern {
            // Keep the widened product's low phase bits in the shader for large frequencies
            11 => shape::wave_cycles(variation),
            _ => shape::inverse_width(stamp.pattern, variation),
        };
        if !extra.is_finite() {
            return None;
        }

        let mut flags = u32::from(planes.is_aligned());
        if stamp.pattern == 12 && extra == 0.0 {
            let offset = u32::try_from(self.half_bell_spans.len()).ok()?;
            flags |= offset.checked_add(1)?.checked_mul(2)?;
            self.half_bell_spans.extend((top..bottom).flat_map(|y| planes.positive_u(y, left, right)));
        }
        let index = u32::try_from(self.batch.stamps.len()).ok()?;
        let mut stored = [0; 64];
        stored[..24].copy_from_slice(&[
            left,
            top,
            right,
            bottom,
            x_step.to_bits(),
            x_row.to_bits(),
            x_base.to_bits(),
            tint[0].to_bits(),
            y_step.to_bits(),
            y_row.to_bits(),
            y_base.to_bits(),
            stamp.blend as u32,
            stamp.pattern as u32,
            variation.to_bits(),
            extra.to_bits(),
            flags,
            tint[0].to_bits(),
            tint[1].to_bits(),
            tint[2].to_bits(),
            tint[3].to_bits(),
            stamp.pattern.saturating_sub(255).max(0) as u32,
            filtering as u32,
            u32::from(stamp.premultiplied),
            0,
        ]);
        for (target, value) in stored[24..48].iter_mut().zip(coordinates.into_iter().flatten()) {
            *target = value.to_bits();
        }
        if let Some(fixed) = fixed_coordinates {
            stored[23] = 1;
            for (target, value) in stored[24..48].iter_mut().zip(fixed.into_iter().flatten()) {
                *target = value;
            }
        }
        self.batch.stamps.push(stored);
        for y in top / TILE_SIDE..bottom.div_ceil(TILE_SIDE) {
            for x in left / TILE_SIDE..right.div_ceil(TILE_SIDE) {
                self.index_count += 1;
                self.tiles[(y * self.tile_columns + x) as usize].push(index);
            }
        }
        Some(())
    }

    fn submit(&mut self, format: OutputFormat) -> Option<Arc<dyn MaterialPlane>> {
        let offsets = self.tiles.len() + 1;
        let mut words = Vec::with_capacity(offsets + self.index_count + self.half_bell_spans.len());
        words.resize(offsets, 0);
        for (tile, indices) in self.tiles.iter_mut().enumerate() {
            words[tile] = u32::try_from(words.len()).ok()?;
            words.append(indices);
        }
        words[offsets - 1] = u32::try_from(words.len()).ok()?;
        words.append(&mut self.half_bell_spans);
        self.index_count = 0;
        let mut formats = self.batch.input_formats.clone();
        if self.previous.is_some() {
            formats.resize(formats.len().max(1), OutputFormat::U16);
            formats[0] = OutputFormat::F32;
        }
        let batch = GpuRaster {
            source: self.previous.as_ref().map(MaterialInput::Device).or(self.batch.source),
            resize_format: if self.previous.is_some() { OutputFormat::F32 } else { self.batch.resize_format },
            input_formats: formats,
            tiles: words,
            stamps: std::mem::take(&mut self.batch.stamps),
            images: self.batch.images.clone(),
            ..self.batch
        };
        let (plane, execution) = self.executor.fx_map(&batch, format, self.cancel)?;
        self.batch.stamps = batch.stamps;
        self.batch.stamps.clear();
        super::evaluation::accumulate_execution(&mut self.execution, execution);
        Some(plane)
    }

    pub fn finish(mut self, format: OutputFormat) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        let plane = self.submit(format)?;
        Some((plane, self.execution?))
    }
}
