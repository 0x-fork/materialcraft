//! Data colours of the graph toolbar: one tone per quick node, so a node is found by its colour.

use craft_theme::{Rgba, Tokens};
use craft_ui::style::TokenGroup;

/// The tones of the quick node buttons and the inks their icons take on them.
#[derive(Clone, Debug, TokenGroup)]
#[group(path = "materialcraft.graph_toolbar")]
pub(crate) struct ToolbarColors {
    pixel_processor: Rgba,
    value_processor: Rgba,
    fx_map: Rgba,
    channels_shuffle: Rgba,
    grayscale_conversion: Rgba,
    blend: Rgba,
    curve: Rgba,
    levels: Rgba,
    hsl: Rgba,
    gradient_map: Rgba,
    gradient_dynamic: Rgba,
    warp: Rgba,
    directional_warp: Rgba,
    transformation: Rgba,
    normal: Rgba,
    bitmap: Rgba,
    text: Rgba,
    svg: Rgba,
    uniform: Rgba,
    emboss: Rgba,
    blur: Rgba,
    directional_blur: Rgba,
    sharpen: Rgba,
    distance: Rgba,
    /// The input nodes and the output.
    port: Rgba,
    ink_light: Rgba,
    ink_dark: Rgba,
    /// The Link creation mode icon, in the colour of a link.
    link: Rgba,
    /// The grips between the groups of row 2.
    grip: Rgba,
}

impl ToolbarColors {
    fn derive(_: &Tokens) -> Self {
        Self {
            pixel_processor: Rgba::rgb(0x23, 0x23, 0x23),
            value_processor: Rgba::rgb(0x23, 0x23, 0x23),
            fx_map: Rgba::rgb(0x44, 0x44, 0x44),
            channels_shuffle: Rgba::rgb(0x6e, 0x6e, 0x6e),
            grayscale_conversion: Rgba::rgb(0x6e, 0x6e, 0x6e),
            blend: Rgba::rgb(0xff, 0xff, 0xff),
            curve: Rgba::rgb(0xb0, 0xe2, 0x00),
            levels: Rgba::rgb(0xa4, 0xe5, 0x62),
            hsl: Rgba::rgb(0x46, 0xf0, 0x61),
            gradient_map: Rgba::rgb(0x36, 0xc9, 0x5e),
            gradient_dynamic: Rgba::rgb(0x2a, 0xa3, 0x54),
            warp: Rgba::rgb(0x00, 0xba, 0xba),
            directional_warp: Rgba::rgb(0x01, 0xa8, 0xc4),
            transformation: Rgba::rgb(0x96, 0xcd, 0xfd),
            normal: Rgba::rgb(0x95, 0x9a, 0xff),
            bitmap: Rgba::rgb(0xc7, 0x7b, 0xf6),
            text: Rgba::rgb(0xd4, 0x89, 0xf9),
            svg: Rgba::rgb(0xe5, 0x98, 0xf9),
            uniform: Rgba::rgb(0xfa, 0x80, 0xbe),
            emboss: Rgba::rgb(0xfe, 0x80, 0x82),
            blur: Rgba::rgb(0xfe, 0x8e, 0x41),
            directional_blur: Rgba::rgb(0xfe, 0xb5, 0x50),
            sharpen: Rgba::rgb(0xff, 0xd5, 0x5c),
            distance: Rgba::rgb(0xf8, 0xe7, 0x51),
            port: Rgba::rgb(0xe1, 0xcb, 0xfd),
            ink_light: Rgba::rgb(0xff, 0xff, 0xff),
            ink_dark: Rgba::rgb(0x33, 0x33, 0x33),
            link: Rgba::rgb(0xff, 0xc1, 0x2e),
            grip: Rgba::rgb(0x0d, 0x0d, 0x0d),
        }
    }

    /// The tone of the quick button that adds `def` and the ink of its icon, or nothing for a plain button.
    pub(super) fn quick(&self, def: &str) -> Option<(Rgba, Rgba)> {
        let (light, dark) = (self.ink_light, self.ink_dark);
        Some(match def {
            "pixel_processor" => (self.pixel_processor, light),
            "value_processor" => (self.value_processor, light),
            "fx_map" => (self.fx_map, light),
            "channels_shuffle" => (self.channels_shuffle, light),
            "grayscale_conversion" => (self.grayscale_conversion, light),
            "blend" => (self.blend, dark),
            "curve" => (self.curve, dark),
            "levels" => (self.levels, dark),
            "hsl" => (self.hsl, dark),
            "gradient_map" => (self.gradient_map, dark),
            "gradient_dynamic" => (self.gradient_dynamic, light),
            "warp" => (self.warp, dark),
            "directional_warp" => (self.directional_warp, dark),
            "transformation" => (self.transformation, dark),
            "normal" => (self.normal, dark),
            "bitmap" => (self.bitmap, dark),
            "text" => (self.text, dark),
            "svg" => (self.svg, dark),
            "uniform" => (self.uniform, dark),
            "emboss" => (self.emboss, dark),
            "blur" => (self.blur, dark),
            "directional_blur" => (self.directional_blur, dark),
            "sharpen" => (self.sharpen, dark),
            "distance" => (self.distance, dark),
            "input_color" | "input_grayscale" | "input_value" | "output" => (self.port, dark),
            _ => return None,
        })
    }

    /// The colour of the Link creation mode icon.
    pub(super) fn link(&self) -> Rgba {
        self.link
    }

    /// The colour of the grips between the groups of row 2.
    pub(super) fn grip(&self) -> Rgba {
        self.grip
    }
}

#[cfg(test)]
mod tests {
    use super::ToolbarColors;
    use craft_theme::{Appearance, Contrast, Mode, Size, TextSize, builtins, contrast_ratio, non_text_contrast_min, resolve};

    #[test]
    fn quick_node_glyphs_have_control_contrast_in_both_modes() {
        let minimum = non_text_contrast_min(Contrast::Standard);
        for mode in [Mode::Light, Mode::Dark] {
            let appearance = Appearance { mode, contrast: Contrast::Standard, size: Size::default(), text_size: TextSize::default(), reduced_motion: false };
            let colors = ToolbarColors::derive(&resolve(&builtins()[0], appearance, None).tokens);

            for (definition, _) in super::super::toolbar::ATOMIC_QUICK.iter().flat_map(|group| group.iter()) {
                if let Some((tone, ink)) = colors.quick(definition) {
                    let ratio = contrast_ratio(tone, ink);
                    assert!(ratio >= minimum, "{definition} in {mode:?}: {ratio} below {minimum}");
                }
            }
        }
    }
}
