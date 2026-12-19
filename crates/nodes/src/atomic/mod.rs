mod bitmap;
mod bitmap_placement;
mod blend;
mod blur;
mod blur_axis;
mod blur_execution;
mod blur_sample;
mod blur_tap;
mod box_filter;
mod channels_shuffle;
mod curve;
mod directional_blur;
mod directional_warp;
mod distance;
mod dot;
mod emboss;
mod font;
mod gradient_dynamic;
mod gradient_map;
mod gray_filter;
mod grayscale_conversion;
mod hsl;
mod input_color;
mod input_grayscale;
pub(crate) mod input_resize;
mod input_value;
mod levels;
mod material_pass;
mod material_plane;
mod normal;
mod output;
mod pattern_map;
mod pixel_processor;
mod sharpen;
mod svg;
mod text;
mod transformation;
mod uniform;
mod value_processor;
mod warp;

mod catalog;
mod direction;

pub(crate) use catalog::defs;
use direction::direction;

pub const ATOMIC: &str = "Atomic nodes";
pub const GRAPH_ITEMS: &str = "Graph items";

pub use bitmap::bitmap_image;
pub use bitmap_placement::BitmapPlacement;
pub use blend::{blend_crop, blend_selected_input, blend_with_opacity};
pub use blur::blur_with;
pub use blur_axis::{BlurAxis, BlurDispatch, BlurExecutor};
pub use blur_execution::BlurExecution;
pub use blur_sample::BlurSample;
pub use blur_tap::BlurTap;
pub use directional_blur::directional_blur_with;
pub use directional_warp::{WarpSampling, directional_warp_sliced, directional_warp_with};
pub use font::text_with_font;
pub use gray_filter::GrayFilter;
pub use levels::{LevelsCurve, levels_fn};
pub use material_pass::MaterialPass;
pub use material_plane::{ComputedImage, MaterialImage, MaterialInput, MaterialPlane};
pub use normal::height_to_normal;
pub use output::{EXPORT_FORMAT_CODES, output_kind};

/// The lookup position of an input value for nodes that map values through a curve or gradient: values outside
/// 0..1 wrap to their fractional part with `repeat`, and clamp to the nearer end without it. Values inside 0..1 are
/// unchanged either way, so 1 stays at the end.
pub(crate) fn address(value: f32, repeat: bool) -> f32 {
    if repeat && !(0.0..=1.0).contains(&value) && value.is_finite() { value - value.floor() } else { value.clamp(0.0, 1.0) }
}
