use super::{ATOMIC, BlurExecution, BlurExecutor, MaterialImage, MaterialInput, MaterialPass, MaterialPlane};
use crate::{CookContext, CookResult, NodeDefinition, node};
use craft_texture::{Image, Kind, Limits, luminance};
use materialcraft_core::OutputFormat;
use rayon::prelude::*;
use std::sync::{Arc, atomic::AtomicBool};

pub(super) fn definition() -> NodeDefinition {
    node("bitmap", "Bitmap", ATOMIC)
        .desc("A bitmap resource of the package, resampled to the node size.")
        .atomic()
        .generator()
        .resource("resource", "Bitmap resource")
        .choice("colour_space", "Color space", &["sRGB", "Linear", "From file"], 2)
        .boolean("color_mode", "Color output", true)
        .choice("resize_mode", "Resize mode", &["Stretch", "Keep aspect ratio", "No resize"], 0)
        .choice("resize_method", "Resize method", &["Smooth", "Nearest"], 0)
        .choice("alignment", "Alignment", &["Centered", "Top left"], 0)
        .color("padding", "Padding color", [0.0, 0.0, 0.0, 0.0])
        .any_out()
        .cook(bitmap)
}

fn bitmap(context: &CookContext) -> CookResult {
    let name = context.text("resource");
    let source = context.bitmap_resource(name);
    if let Some(placement) = Placement::of(context)
        && let Some(source) = source.as_ref()
    {
        return Ok(vec![placement.image(source, [context.w, context.h], context.b("color_mode"), OutputFormat::F32, None)?]);
    }
    let image = bitmap_image(source, name, [context.w, context.h], context.b("color_mode"), context.tile, context.format)?;
    Ok(vec![image])
}

/// How a bitmap sits in the node when it is not simply stretched over it with smooth filtering.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    /// 0 stretch, 1 keep aspect ratio, 2 no resize
    mode: i32,
    nearest: bool,
    top_left: bool,
    padding: [f32; 4],
}

impl Placement {
    /// The node's placement, or `None` for a smooth stretch, which the resize and device paths draw.
    pub fn of(context: &CookContext) -> Option<Placement> {
        let placement = Placement {
            mode: context.i("resize_mode"),
            nearest: context.i("resize_method") == 1,
            top_left: context.i("alignment") == 1,
            padding: context.v4("padding"),
        };
        (placement.mode != 0 || placement.nearest).then_some(placement)
    }

    /// The source drawn into a `w` × `h` node. Pixels the source does not cover take the padding colour.
    pub fn image(self, source: &Image, [w, h]: [u32; 2], color: bool, format: OutputFormat, cancel: Option<&AtomicBool>) -> Result<Image, String> {
        let (sw, sh) = (source.width().max(1) as f32, source.height().max(1) as f32);
        let (fw, fh) = (w as f32, h as f32);
        // The drawn size of the source in node pixels
        let (dw, dh) = match self.mode {
            1 => {
                // Whole pixels, at least one per axis, so a thin source still covers a row or column
                let scale = (fw / sw).min(fh / sh);
                ((sw * scale).round().max(1.0), (sh * scale).round().max(1.0))
            }
            2 => (sw, sh),
            _ => (fw, fh),
        };
        let (ox, oy) = if self.top_left { (0.0, 0.0) } else { (((fw - dw) * 0.5).floor(), ((fh - dh) * 0.5).floor()) };
        // A smooth reduction filters the source down to the drawn size first: bilinear lookups alone read only a 2×2
        // footprint and would skip detail
        let reduced =
            (!self.nearest && (dw < sw || dh < sh)).then(|| box_reduced(source, dw.round().max(1.0) as u32, dh.round().max(1.0) as u32, cancel)).transpose()?;
        let source = reduced.as_ref().unwrap_or(source);
        // Placement keeps every channel, padding alpha included; the output conversion comes last
        let kind = if color { Kind::Color } else { Kind::Gray };
        let image = generate(w, h, kind, cancel, |x, y| {
            let (u, v) = ((x as f32 + 0.5 - ox) / dw, (y as f32 + 0.5 - oy) / dh);
            let pixel = if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                self.padding
            } else if self.nearest {
                source.sample_nearest_axes(u, v, [false; 2])
            } else {
                crate::texture_sampler::sample(source, [u, v], [false; 2], OutputFormat::F32, None)
            };
            let output = if color { pixel } else { [luminance(pixel); 4] };
            Ok(crate::output_precision::store_pixel(output, format))
        })?;
        Ok(image.with_integer_sampling(crate::output_precision::integer_sampling(format)))
    }
}

fn check_cancel(cancel: Option<&AtomicBool>) -> Result<(), String> {
    if cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
        return Err("cook cancelled".into());
    }
    Ok(())
}

// Stop parallel workers on cancellation and discard the partial image
fn generate(w: u32, h: u32, kind: Kind, cancel: Option<&AtomicBool>, pixel: impl Fn(u32, u32) -> Result<[f32; 4], String> + Sync) -> Result<Image, String> {
    check_cancel(cancel)?;
    let limits = Limits::default();
    let len = limits.check(w, h, kind).map_err(|error| error.to_string())?;
    let mut data = Vec::new();
    data.try_reserve_exact(len).map_err(|error| error.to_string())?;
    data.resize(len, 0.0);
    let channels = kind.channels();
    data.par_chunks_mut(w as usize * channels).enumerate().try_for_each(|(y, row)| {
        for (x, out) in row.chunks_exact_mut(channels).enumerate() {
            if x.is_multiple_of(256) {
                check_cancel(cancel)?;
            }
            out.copy_from_slice(&pixel(x as u32, y as u32)?[..channels]);
        }
        Ok::<_, String>(())
    })?;
    check_cancel(cancel)?;
    Image::from_data(w, h, kind, data, &limits).map_err(|error| error.to_string())
}

/// `source` reduced to `w` × `h` (each no larger than the source's) by averaging every texel each output pixel covers, for
/// any ratio: a texel on a footprint's edge counts for its share.
fn box_reduced(source: &Image, w: u32, h: u32, cancel: Option<&AtomicBool>) -> Result<Image, String> {
    let (sw, sh) = (source.width().max(1), source.height().max(1));
    let (w, h) = (w.clamp(1, sw), h.clamp(1, sh));
    let (step_x, step_y) = (f64::from(sw) / f64::from(w), f64::from(sh) / f64::from(h));
    // The share of texel `t` inside the span `[start, end)`
    let share = |t: u32, start: f64, end: f64| (end.min(f64::from(t) + 1.0) - start.max(f64::from(t))).max(0.0);
    generate(w, h, Kind::Color, cancel, |x, y| {
        let (left, top) = (f64::from(x) * step_x, f64::from(y) * step_y);
        let (right, bottom) = (left + step_x, top + step_y);
        // f64 sums: an f32 sum stops growing at 2^24 texels, which a large bitmap reaches
        let mut sum = [0.0f64; 4];
        let mut weight = 0.0;
        for ty in top as u32..(bottom.ceil() as u32).min(sh) {
            let wy = share(ty, top, bottom);
            for tx in left as u32..(right.ceil() as u32).min(sw) {
                // One output pixel can cover the entire source
                if (tx - left as u32).is_multiple_of(256) {
                    check_cancel(cancel)?;
                }
                let texel_weight = wy * share(tx, left, right);
                let texel = source.get(i64::from(tx), i64::from(ty), false);
                for (total, value) in sum.iter_mut().zip(texel) {
                    *total += f64::from(value) * texel_weight;
                }
                weight += texel_weight;
            }
        }
        Ok(if weight > 0.0 { sum.map(|total| (total / weight) as f32) } else { [0.0; 4] })
    })
}

/// Cook an already decoded resource, including recovery after a failed device submission.
pub fn bitmap_image(source: Option<Image>, name: &str, [w, h]: [u32; 2], color: bool, tile: bool, format: OutputFormat) -> Result<Image, String> {
    let image = match source {
        Some(image)
            if image.integer_sampling()
                && ((image.width(), image.height()) != (w, h) || (!color && image.kind() == Kind::Color))
                && [image.width(), image.height(), w, h].into_iter().all(u32::is_power_of_two) =>
        {
            // The first filtered level converts RGB to its channel mean before storing it.
            let kind = if color { image.kind() } else { Kind::Gray };
            crate::resize_bound_image(image, (w, h), kind, OutputFormat::U16, format, [false; 2])
        }
        Some(image) => image.resize(w, h, tile),
        None if name.is_empty() => Image::generate_uv(w, h, Kind::Color, |u, v| {
            let c = if ((u * 8.0) as i32 + (v * 8.0) as i32) % 2 == 0 { 0.8 } else { 0.2 };
            [c, c, c, 1.0]
        }),
        None => return Err(format!("no bitmap resource `{name}`")),
    };

    Ok(if color { image.to_color() } else { image.to_gray() })
}

pub(super) fn gpu_bitmap(
    context: &CookContext<'_>,
    source: Option<MaterialInput<'_>>,
    executor: &dyn BlurExecutor,
    cancel: Option<&AtomicBool>,
) -> Option<(Kind, Arc<dyn MaterialPlane>, BlurExecution)> {
    let target = [context.w, context.h];
    let kind = if context.b("color_mode") { Kind::Color } else { Kind::Gray };
    let Some(source) = source else {
        if !context.text("resource").is_empty() {
            return None;
        }

        let (plane, execution) = executor.material_pass(&MaterialPass::Bitmap, &[], target, kind, context.format, cancel)?;
        return Some((kind, plane, execution));
    };

    let MaterialInput::Host(image) = source else { return None };
    if !image.is_portable_unorm() {
        return None;
    }

    if !image.integer_sampling() {
        if super::material_pass::oversized_box(source.size(), target) {
            return None;
        }

        // The upload tag leaves the decoded samples and CPU fallback unchanged
        // LinearBitmap reads raw floats with Image::resize weights
        let upload = image.clone().with_integer_sampling(true);
        let pass = MaterialPass::LinearBitmap { tile: context.tile };
        let (plane, execution) = executor.material_pass(&pass, &[Some(MaterialInput::Host(&upload))], target, kind, context.format, cancel)?;
        return Some((kind, plane, execution));
    }

    // Odd raster filtering and its distinct sampled precision stay with the external image bridge
    if (source.size() != target || source.kind() == Kind::Color && kind == Kind::Gray) && !source.size().into_iter().chain(target).all(u32::is_power_of_two) {
        return None;
    }

    let mut previous = None;
    let mut stats = None;
    loop {
        let input = previous.as_ref().map(MaterialInput::Device).unwrap_or(source);
        let [w, h] = input.size();
        let (x, y) = crate::texture_sampler::next_bound_size((w, h), (target[0], target[1]));
        let last = [x, y] == target;

        // Reduce RGB before the first store, but defer expansion of a gray source to its final level
        let stored = if last || kind == Kind::Gray { kind } else { input.kind() };
        let (plane, execution) = executor.material_pass(&MaterialPass::Bitmap, &[Some(input)], [x, y], stored, context.format, cancel)?;
        crate::pattern::accumulate_execution(&mut stats, execution);
        if last {
            return Some((kind, plane, stats?));
        }

        previous = Some(MaterialImage::new([x, y], stored, context.format, plane, || None));
    }
}

#[cfg(test)]
mod placement_tests {
    use super::*;
    use crate::resolve_params;
    use materialcraft_core::Value;
    use std::collections::BTreeMap;

    fn placed(mode: u32, top_left: bool) -> Image {
        // A 2:1 white source in a square node with a red padding
        let source = Image::filled(8, 4, Kind::Color, [1.0; 4]);
        let params = resolve_params(
            &definition(),
            &BTreeMap::from([
                ("resize_mode".into(), Value::Enum(mode)),
                ("alignment".into(), Value::Enum(u32::from(top_left))),
                ("padding".into(), Value::Color([1.0, 0.0, 0.0, 1.0])),
            ]),
        );
        let vars = BTreeMap::new();
        let context = CookContext {
            input_formats: &[],
            format: OutputFormat::F32,
            w: 8,
            h: 8,
            seed: 0,
            tile: false,
            inputs: &[],
            params: &params,
            resource: &|_| None,
            vars: &vars,
        };
        Placement::of(&context).expect("placed").image(&source, [8, 8], true, OutputFormat::F32, None).unwrap()
    }

    #[test]
    fn kept_aspect_fits_the_width_and_pads_the_rest() {
        let padded = |image: &Image, y| image.get(4, y, false)[1] == 0.0;
        let centered = placed(1, false);
        let top = placed(1, true);

        assert!(padded(&centered, 0) && !padded(&centered, 3) && padded(&centered, 7), "centred: padding above and below");
        assert!(!padded(&top, 0) && padded(&top, 7), "top left: padding only below");
    }

    #[test]
    fn no_resize_keeps_the_source_size() {
        // The 8 × 4 source covers half the rows of the 8 × 8 node
        let image = placed(2, true);
        let covered = (0..8).filter(|&y| image.get(0, y, false)[1] > 0.0).count();

        assert_eq!(covered, 4);
    }

    fn placement() -> Placement {
        Placement { mode: 0, nearest: false, top_left: false, padding: [0.0; 4] }
    }

    #[test]
    fn a_grayscale_output_converts_the_sampled_colour() {
        let red = Image::filled(4, 4, Kind::Color, [1.0, 0.0, 0.0, 1.0]);
        let placed = Placement { mode: 2, ..placement() }.image(&red, [4, 4], false, OutputFormat::F32, None).unwrap();
        // All channels reach the conversion, so red is darker than white
        assert!(placed.get_gray(1, 1, false) < 1.0);
    }

    #[test]
    fn a_thin_fitted_source_stays_visible() {
        // 16 × 1 fitted into 8 × 8 is half a pixel tall; it still covers one row
        let line = Image::filled(16, 1, Kind::Color, [1.0; 4]);
        for nearest in [false, true] {
            let placed = Placement { mode: 1, nearest, ..placement() }.image(&line, [8, 8], true, OutputFormat::F32, None).unwrap();
            let covered = (0..8).filter(|&y| placed.get(4, y, false)[0] > 0.5).count();
            assert!(covered >= 1, "nearest {nearest}: the line shows");
        }
    }

    #[test]
    fn a_smooth_reduction_keeps_thin_lines_in_proportion() {
        // White columns cover a quarter of the source; 63 is no whole multiple of the drawn 8
        let lines = Image::generate(63, 63, Kind::Gray, |x, _| if x % 8 == 3 || x % 8 == 4 { [1.0; 4] } else { [0.0; 4] });
        let placed = Placement { mode: 1, ..placement() }.image(&lines, [8, 8], false, OutputFormat::F32, None).unwrap();
        let mean = (0..8).map(|x| placed.get_gray(x, 4, false)).sum::<f32>() / 8.0;
        assert!(mean > 0.05 && mean < 0.75, "the reduction averages the lines, mean {mean}");
    }
}
