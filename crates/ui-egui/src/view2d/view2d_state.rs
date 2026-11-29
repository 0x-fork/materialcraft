use std::sync::Arc;

use craft_ui::canvas::{HandTool, NavigationOptions};
use craft_ui::primitives::Revision;
use egui::Pos2;
use materialcraft_engine::image::Image;

use super::histogram::Histogram;

/// What the 2D view keeps between frames
pub struct View2dState {
    /// The last shown image (RGBA8, for `view.screenshot`)
    pub shown: Option<(u32, u32, Arc<Vec<u8>>)>,
    /// Alpha handling used when the retained pixels were last displayed
    pub shown_premultiplied: bool,
    /// The picture revision `shown` holds the pixels of: `shown` is filled once per revision
    pub(super) shown_revision: Option<Revision>,
    /// The histogram of the shown image, keyed by the image and the counted channel
    pub(super) histogram: Option<(u64, Histogram)>,
    /// The background image file and the image decoded from it; none when the file could not be shown
    pub(super) background: Option<(String, Option<Arc<Image>>)>,
    /// Width and height of the image shown last frame
    pub(super) image_size: Option<[u32; 2]>,
    /// The pixel the pointer was last over, from the top-left corner
    pub(super) hover: Option<[u32; 2]>,
    /// The UV edges of the 3D view's mesh, keyed by the mesh
    pub(super) uv_edges: Option<(String, Arc<Vec<[Pos2; 2]>>)>,
    /// The canvas tool a primary drag pans with while the Information panel is closed; it keeps its drag and glide
    /// between passes, as the tool host asks of the tool's owner.
    pub(super) hand: HandTool,
    /// The image canvas's rect last pass, where a holding fit places the image
    pub(super) area: Option<egui::Rect>,
}

impl Default for View2dState {
    fn default() -> Self {
        View2dState {
            shown: None,
            shown_premultiplied: false,
            shown_revision: None,
            histogram: None,
            background: None,
            image_size: None,
            hover: None,
            uv_edges: None,
            hand: HandTool::new(NavigationOptions::default()),
            area: None,
        }
    }
}
