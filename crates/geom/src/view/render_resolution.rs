use serde::{Deserialize, Serialize};

use super::View3d;

/// The source dimensions and scale of a rendered frame. A camera can override the renderer's choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RenderResolution {
    pub viewport: bool,
    pub size: [u32; 2],
    pub scale: u32,
}

impl Default for RenderResolution {
    fn default() -> Self {
        Self { viewport: false, size: [1920, 1080], scale: 100 }
    }
}

impl RenderResolution {
    /// Before the renderer had its own settings, a camera without an override filled the viewport.
    pub(super) fn legacy() -> Self {
        Self { viewport: true, ..Self::default() }
    }

    pub(super) fn sanitized(mut self) -> Self {
        self.size = self.size.map(|side| side.clamp(View3d::MIN_RENDER_SIDE, View3d::MAX_RENDER_SIDE));
        if !View3d::RENDER_SCALES.contains(&self.scale) {
            self.scale = Self::default().scale;
        }
        self
    }
}
