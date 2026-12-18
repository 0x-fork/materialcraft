//! Theme colours for material node types and the graph toolbar.

use craft_theme::{Rgba, Tokens};
use craft_ui::style::TokenGroup;

// Definitions on the same line share a default swatch and keep their individual theme tokens.
macro_rules! node_palette {
    ($($($field:ident)|+: ($r:literal, $g:literal, $b:literal)),+ $(,)?) => {
        #[derive(Clone, Debug, TokenGroup)]
        #[group(path = "materialcraft.graph_toolbar")]
        pub(crate) struct MaterialColors {
            ink_light: Rgba,
            pub(super) unknown: Rgba,
            ink_dark: Rgba,
            pub(super) link: Rgba,
            pub(super) grip: Rgba,
            $($($field: Rgba,)+)+
        }

        impl MaterialColors {
            fn derive(_: &Tokens) -> Self {
                Self {
                    ink_light: Rgba::WHITE,
                    unknown: Rgba::rgb(83, 86, 94),
                    ink_dark: Rgba::rgb(0x33, 0x33, 0x33),
                    link: Rgba::rgb(0xff, 0xc1, 0x2e),
                    grip: Rgba::rgb(0x0d, 0x0d, 0x0d),
                    $($($field: Rgba::rgb($r, $g, $b),)+)+
                }
            }

            pub(super) fn tone(&self, def: &str) -> Rgba {
                match def {
                    $($(stringify!($field) => self.$field,)+)+
                    _ => self.unknown,
                }
            }
        }
    };
}

node_palette! {
    pixel_processor | value_processor: (70, 70, 70),
    fx_map: (136, 136, 136),
    channels_shuffle | grayscale_conversion | blend: (248, 248, 247),
    curve: (185, 227, 60),
    levels: (196, 224, 118),
    hsl: (100, 207, 79),
    gradient_map: (44, 179, 110),
    gradient_dynamic: (38, 119, 78),
    warp: (32, 179, 156),
    directional_warp: (55, 186, 204),
    transformation: (160, 208, 237),
    normal: (132, 155, 231),
    bitmap | text | svg: (232, 152, 193),
    uniform: (226, 103, 151),
    emboss: (237, 133, 116),
    blur: (240, 151, 65),
    directional_blur: (249, 182, 116),
    sharpen: (248, 218, 82),
    distance: (253, 231, 111),
    input_color | input_grayscale | input_value | output: (184, 152, 217),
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
