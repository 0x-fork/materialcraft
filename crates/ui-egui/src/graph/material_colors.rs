//! Theme colours for material node types and the graph toolbar.

use craft_theme::{Rgba, Tokens};
use craft_ui::style::TokenGroup;

// Each named swatch is also an independently overridable theme token
macro_rules! node_palette {
    ($($field:ident: ($r:literal, $g:literal, $b:literal)),+ $(,)?) => {
        #[derive(Clone, Debug, TokenGroup)]
        #[group(path = "materialcraft.graph_toolbar")]
        pub(crate) struct MaterialColors {
            ink_light: Rgba,
            pub(super) unknown: Rgba,
            ink_dark: Rgba,
            pub(super) link: Rgba,
            pub(super) grip: Rgba,
            $($field: Rgba,)+
        }

        impl MaterialColors {
            fn derive(_: &Tokens) -> Self {
                Self {
                    ink_light: Rgba::WHITE,
                    unknown: Rgba::rgb(83, 86, 94),
                    ink_dark: Rgba::rgb(0x33, 0x33, 0x33),
                    link: Rgba::rgb(0xff, 0xc1, 0x2e),
                    grip: Rgba::rgb(0x0d, 0x0d, 0x0d),
                    $($field: Rgba::rgb($r, $g, $b),)+
                }
            }

            pub(super) fn tone(&self, def: &str) -> Rgba {
                match def {
                    $(stringify!($field) => self.$field,)+
                    _ => self.unknown,
                }
            }
        }
    };
}

node_palette! {
    pixel_processor: (84, 85, 118),
    value_processor: (74, 102, 117),
    fx_map: (98, 84, 117),
    channels_shuffle: (104, 92, 113),
    grayscale_conversion: (103, 108, 112),
    blend: (103, 116, 128),
    curve: (108, 123, 49),
    levels: (100, 125, 64),
    hsl: (65, 121, 71),
    gradient_map: (53, 123, 89),
    gradient_dynamic: (50, 116, 86),
    warp: (40, 123, 123),
    directional_warp: (51, 112, 132),
    transformation: (72, 111, 146),
    normal: (88, 95, 162),
    bitmap: (121, 89, 154),
    text: (134, 83, 146),
    svg: (148, 79, 140),
    uniform: (155, 78, 120),
    emboss: (166, 80, 88),
    blur: (154, 89, 53),
    directional_blur: (146, 98, 52),
    sharpen: (134, 104, 35),
    distance: (120, 108, 40),
    input_color: (131, 90, 137),
    input_grayscale: (91, 104, 127),
    input_value: (87, 108, 136),
    output: (55, 116, 71),
    dot: (85, 110, 112),
    graph_instance: (147, 71, 95),

}

impl MaterialColors {
    pub(super) fn glyph_ink(&self, tone: Rgba, contrast: craft_theme::Contrast) -> Rgba {
        let ink =
            if craft_theme::contrast_ratio(self.ink_light, tone) > craft_theme::contrast_ratio(self.ink_dark, tone) { self.ink_light } else { self.ink_dark };
        craft_theme::ensure_contrast(ink, tone, craft_theme::non_text_contrast_min(contrast))
    }
}
