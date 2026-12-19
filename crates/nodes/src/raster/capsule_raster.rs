use super::capsule_segment::CapsuleSegment;

const MAX_GRID_SIDE: usize = 128;

// Bound CPU index storage by the largest grid the device path accepts
const MAX_BIN_ENTRIES: usize = MAX_GRID_SIDE * MAX_GRID_SIDE * CapsuleRaster::MAX_GPU_BIN;

pub(crate) struct CapsuleRaster {
    segments: Vec<CapsuleSegment>,
    radius: f32,
    grid_side: usize,
    cell_size: [f32; 2],
    bins: Vec<Vec<u32>>,
    image_size: [f32; 2],
    tile: bool,
}

impl CapsuleRaster {
    pub(crate) const MAX_GPU_BIN: usize = 512;

    pub fn try_new(segments: Vec<CapsuleSegment>, radius: f32, w: u32, h: u32, tile: bool, max_bin: usize) -> Option<Self> {
        // Keep bins at least eight pixels wide on the long axis and large enough for thick strokes
        const MIN_CELL_PX: f32 = 8.0;
        const CELL_REACHES: f32 = 4.0;

        let radius = if radius.is_finite() { radius.max(0.0) } else { 0.0 };
        let reach = radius + 1.0;
        let grid_side = ((w.max(h) as f32 / (reach * CELL_REACHES).max(MIN_CELL_PX)) as usize).clamp(1, MAX_GRID_SIDE);
        let cell_size = [w as f32 / grid_side as f32, h as f32 / grid_side as f32];
        let mut bins: Vec<Vec<u32>> = vec![Vec::new(); grid_side * grid_side];
        let mut remaining = MAX_BIN_ENTRIES;

        let span = |start: f32, end: f32, cell: f32| {
            let first = ((start.min(end) - reach) / cell).floor() as i64;
            let last = ((start.max(end) + reach) / cell).floor() as i64;
            let limit = grid_side as i64 - 1;

            // Only wrapping spans may start outside the grid and visit each bin once
            if tile { (first, last.min(first.saturating_add(limit))) } else { (first.max(0), last.min(limit)) }
        };

        for (index, segment) in segments.iter().enumerate() {
            if !segment.start.iter().chain(&segment.end).all(|v| v.is_finite()) {
                continue;
            }

            let (x0, x1) = span(segment.start[0], segment.end[0], cell_size[0]);
            let (y0, y1) = span(segment.start[1], segment.end[1], cell_size[1]);
            if x0 > x1 || y0 > y1 {
                continue;
            }

            // Each nonempty axis spans at most one grid side
            let entries = ((x1 - x0 + 1) * (y1 - y0 + 1)) as usize;
            remaining = remaining.checked_sub(entries)?;

            for gy in y0..=y1 {
                let row = gy.rem_euclid(grid_side as i64) as usize * grid_side;
                for gx in x0..=x1 {
                    let bin = bins.get_mut(row + gx.rem_euclid(grid_side as i64) as usize)?;
                    if bin.len() >= max_bin {
                        return None;
                    }

                    bin.push(index as u32);
                }
            }
        }

        Some(CapsuleRaster { segments, radius, grid_side, cell_size, bins, image_size: [w as f32, h as f32], tile })
    }

    /// Pack the built-in font's unit-weight strokes for text.wgsl. Each bin
    /// spans two adjacent offsets and contains word addresses of segment data.
    pub fn text_geometry(&self) -> Option<Vec<u32>> {
        let header = 4 + self.bins.len() + 1;
        let segments = header + self.bins.iter().map(Vec::len).sum::<usize>();
        const STRIDE: usize = 6;
        let mut words = Vec::with_capacity(segments + STRIDE * self.segments.len());
        words.extend([self.cell_size[0].to_bits(), self.cell_size[1].to_bits(), self.radius.to_bits(), self.grid_side as u32]);
        let mut offset = header;
        words.push(offset as u32);
        for bin in &self.bins {
            offset += bin.len();
            words.push(offset as u32);
        }
        for &index in self.bins.iter().flatten() {
            words.push(u32::try_from(segments + index as usize * STRIDE).ok()?);
        }
        for segment in &self.segments {
            // Beyond this range subpixel distances cannot be represented
            if !segment.start.iter().chain(&segment.end).all(|v| v.abs() < 16_777_216.0) {
                return None;
            }

            let [x, y] = segment.start;
            let [dx, dy] = [segment.end[0] - x, segment.end[1] - y];
            let length_squared = (dx * dx + dy * dy).max(1e-12);
            words.extend([x, y, dx, dy, length_squared, length_squared.recip()].map(f32::to_bits));
        }
        Some(words)
    }

    /// Coverage (0..1, the strongest segment's weight) at pixel coordinates `(x, y)`
    pub fn coverage(&self, x: f32, y: f32) -> f32 {
        let (gx, gy) = (((x / self.cell_size[0]) as usize).min(self.grid_side - 1), ((y / self.cell_size[1]) as usize).min(self.grid_side - 1));
        let mut best = 0.0f32;
        for &index in self.bins.get(gy * self.grid_side + gx).into_iter().flatten() {
            let Some(segment) = self.segments.get(index as usize) else { continue };
            let (mut px, mut py) = (x - segment.start[0], y - segment.start[1]);
            if self.tile {
                px -= (px / self.image_size[0]).round() * self.image_size[0];
                py -= (py / self.image_size[1]).round() * self.image_size[1];
            }
            let (dx, dy) = (segment.end[0] - segment.start[0], segment.end[1] - segment.start[1]);
            let t = ((px * dx + py * dy) / (dx * dx + dy * dy).max(1e-12)).clamp(0.0, 1.0);
            let d = ((px - dx * t).powi(2) + (py - dy * t).powi(2)).sqrt();
            best = best.max((self.radius - d + 0.5).clamp(0.0, 1.0) * segment.weight);
        }
        best
    }
}
