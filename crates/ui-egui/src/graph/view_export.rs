//! Row 1's "Export the full graph view at 1:1 resolution" (`ui.graph.exportView`): the material graph's canvas, all
//! of it, as a PNG with one graph unit per pixel and a clear background. The canvas shows the graph a window-sized
//! tile at a time at 1:1, without its grid; each tile is captured over a black and then a white ground, the two
//! captures give each pixel's colour and opacity, and the camera returns to where it was.

use craft_behavior::kurbo::Rect as DocRect;
use craft_ui::runtime::windows::{ScreenshotSlot, WindowHost};

use crate::MaterialCraftApp;
use crate::i18n::tr;
use crate::state::GraphCamera;

/// The frames a tile's camera or ground is shown before its capture: the canvas draws it, then its node faces arrive.
const SETTLE_FRAMES: u8 = 2;

/// The pixels each capture leaves out along the canvas's edges, where the panel's edge and shadow lie over it.
const INSET: usize = 32;

/// The largest window capture a tile takes, in bytes.
const MAX_CAPTURE_BYTES: usize = 512 << 20;

/// An export under way.
pub(crate) struct ViewExport {
    /// The graph's extent the image covers, in graph units: one pixel each.
    extent: DocRect,
    /// The image's size in pixels, and its RGBA pixels.
    size: [usize; 2],
    pixels: Vec<u8>,
    /// The first frame supplies the canvas size and pixel density for the tile grid.
    tile_count: usize,
    tile: [usize; 2],
    view: egui::Rect,
    pixels_per_point: f32,
    next: usize,
    /// Frames left before the next capture, the capture awaited, and the tile's capture over the black ground while
    /// the white one is taken.
    settle: u8,
    capture: Option<ScreenshotSlot>,
    dark: Option<std::sync::Arc<egui::ColorImage>>,
    /// The camera to return to, the path the image is written to (none in the browser) and the name the browser's
    /// download offers.
    camera: GraphCamera,
    path: Option<String>,
    #[cfg(target_arch = "wasm32")]
    name: String,
    /// The package and graph exported, its revision and the node selection at the start: opening another graph, an
    /// edit or another selection stops the export, as its tiles' two captures must show the same scene
    graph: (u64, usize),
    revision: u64,
    selection: Vec<materialcraft_engine::core::NodeId>,
}

/// Exports the open material graph's whole view to `path`: now when the canvas has framed it, else once the canvas
/// frames it (a graph an automation request opened in the same pass).
pub(crate) fn request(app: &mut MaterialCraftApp, path: Option<String>) {
    let graph = (app.session.document_id, app.session.graph);
    if app.graph.extent_graph == Some(graph) {
        start(app, path);
    } else {
        app.graph.export_pending = Some((graph, path));
    }
}

/// Starts an export the canvas waited to frame its graph for, after the pass that framed it.
pub(crate) fn start_pending(app: &mut MaterialCraftApp) {
    let Some((graph, path)) = app.graph.export_pending.take() else { return };
    if graph != (app.session.document_id, app.session.graph) {
        return app.toast(tr("The graph view export stopped: another graph was opened"), true);
    }

    start(app, path);
}

/// Allocate the 1:1 RGBA image only when the PNG encoder can represent both dimensions.
fn image_buffer([width, height]: [usize; 2]) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || u32::try_from(width).is_err() || u32::try_from(height).is_err() {
        return None;
    }

    let bytes = width.checked_mul(height)?.checked_mul(4)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(bytes).ok()?;
    pixels.resize(bytes, 0);
    Some(pixels)
}

fn start(app: &mut MaterialCraftApp, path: Option<String>) {
    let extent = app.graph.extent;
    let graph = (app.session.document_id, app.session.graph);
    // The extent is the one the canvas framed last: a graph opened since has not been framed yet
    if app.graph.extent_graph != Some(graph)
        || app.session.graph().is_err()
        || app.graph.view_export.is_some()
        || extent.area() <= 0.0
        || !app.graph.view.is_positive()
    {
        return app.toast(tr("The open graph has no view to export"), true);
    }

    let size = [extent.width().ceil() as usize, extent.height().ceil() as usize];
    let Some(pixels) = image_buffer(size) else {
        return app.toast(tr("The graph view is too large to export at 1:1"), true);
    };

    app.graph.view_export = Some(ViewExport {
        extent,
        pixels,
        size,
        tile_count: 0,
        tile: [0; 2],
        view: egui::Rect::NOTHING,
        pixels_per_point: 0.0,
        next: 0,
        settle: SETTLE_FRAMES,
        capture: None,
        dark: None,
        camera: app.ui.graph_camera,
        path,
        #[cfg(target_arch = "wasm32")]
        name: app.session.graph().map(|graph| graph.name.clone()).unwrap_or_default(),
        graph,
        revision: app.session.revision(),
        selection: app.session.selection.clone(),
    });
}

/// The share of the running export done, for the status bar.
pub(crate) fn progress(app: &MaterialCraftApp) -> Option<f32> {
    let export = app.graph.view_export.as_ref()?;
    Some(if export.tile_count == 0 { 0.0 } else { export.next as f32 / export.tile_count as f32 })
}

/// The ground the canvas draws while an export captures it, without the grid: black, then white for the same tile.
pub(crate) fn ground(app: &MaterialCraftApp) -> Option<egui::Color32> {
    let export = app.graph.view_export.as_ref()?;
    Some(if export.dark.is_some() { egui::Color32::WHITE } else { egui::Color32::BLACK })
}

/// Advances a running export by one frame: shows the next tile, captures it over both grounds, and saves the image
/// after the last.
pub(crate) fn step(app: &mut MaterialCraftApp, ctx: &egui::Context) {
    let Some(export) = app.graph.view_export.as_mut() else { return };
    ctx.request_repaint();
    let ppp = ctx.pixels_per_point();
    if export.graph != (app.session.document_id, app.session.graph) {
        // Another graph opened: its captures would not belong to this image, and the camera is now that graph's
        app.graph.view_export = None;
        return app.toast(tr("The graph view export stopped: another graph was opened"), true);
    }
    if export.revision != app.session.revision() || export.selection != app.session.selection {
        let camera = export.camera;
        app.graph.view_export = None;
        app.ui.graph_camera = camera;
        return app.toast(tr("The graph view export stopped: the graph changed while it was captured"), true);
    }
    if export.tile_count > 0 && (export.view != app.graph.view || export.pixels_per_point != ppp) {
        if export.next == 0 && export.dark.is_none() && export.capture.is_none() {
            // Nothing captured yet: the tiles are laid out again for the canvas as it is now
            export.tile_count = 0;
            export.settle = SETTLE_FRAMES;
        } else {
            // The tiles were laid out for the canvas as it was: a resized canvas or a new density would mix other
            // pixels in
            let camera = export.camera;
            app.graph.view_export = None;
            app.ui.graph_camera = camera;
            return app.toast(tr("The graph view export stopped: the graph view changed size"), true);
        }
    }
    if export.tile_count == 0 {
        let view = app.graph.view;
        export.view = view;
        export.pixels_per_point = ppp;
        let [width, height] = export.size;
        let side = |points: f32| ((points * ppp).floor() as usize).saturating_sub(2 * INSET).max(1);
        let tile = [side(view.width()), side(view.height())];
        export.tile = tile;

        // There are at most as many tiles as pixels in the checked image
        export.tile_count = width.div_ceil(tile[0]) * height.div_ceil(tile[1]);
    }

    // Compute only this tile's origin, even when the canvas shows very few pixels
    let columns = export.size[0].div_ceil(export.tile[0]);
    let x = (export.next % columns) * export.tile[0];
    let y = (export.next / columns) * export.tile[1];

    // The tile's top-left `INSET` pixels in from the canvas's top-left, one graph unit per pixel
    let pan = [export.extent.x0 + x as f64 - INSET as f64, export.extent.y0 + y as f64 - INSET as f64];
    app.ui.graph_camera = GraphCamera { pan, zoom: 1.0 / ppp, center_anchor: None };

    if export.settle > 0 {
        export.settle -= 1;
        return;
    }
    let Some(capture) = &export.capture else {
        export.capture = Some(WindowHost::of(ctx).screenshot(egui::ViewportId::ROOT, MAX_CAPTURE_BYTES));
        return;
    };
    let image = match capture.take() {
        None => return,
        Some(Ok(image)) => image,
        Some(Err(error)) => {
            let camera = export.camera;
            app.graph.view_export = None;
            app.ui.graph_camera = camera;
            return app.toast(format!("{}: {error:?}", tr("Couldn't export the graph view")), true);
        }
    };
    export.capture = None;
    export.settle = SETTLE_FRAMES;
    let Some(dark) = export.dark.take() else {
        export.dark = Some(image);
        return;
    };
    let origin = [(app.graph.view.min.x * ppp).round() as usize + INSET, (app.graph.view.min.y * ppp).round() as usize + INSET];
    paste(export, &dark, &image, origin, [x, y]);
    export.next += 1;
    if export.next == export.tile_count {
        finish(app);
    }
}

/// Copies the tile at `at` in the image out of its captures over black and over white, where the canvas starts at
/// `origin`. A pixel of opacity `a` and colour `c` reads `a·c` over black and `a·c + (1 − a)` over white, so the
/// difference gives `a` and the dark capture `c`.
fn paste(export: &mut ViewExport, dark: &egui::ColorImage, light: &egui::ColorImage, origin: [usize; 2], at: [usize; 2]) {
    let [width, height] = export.size;
    let size = [dark.size[0].min(light.size[0]), dark.size[1].min(light.size[1])];
    let columns = export.tile[0].min(width - at[0]).min(size[0].saturating_sub(origin[0]));
    let rows = export.tile[1].min(height - at[1]).min(size[1].saturating_sub(origin[1]));
    for row in 0..rows {
        let dark_row = (origin[1] + row) * dark.size[0] + origin[0];
        let light_row = (origin[1] + row) * light.size[0] + origin[0];
        let to = ((at[1] + row) * width + at[0]) * 4;
        for column in 0..columns {
            let pixel = unmatte(dark.pixels[dark_row + column].to_array(), light.pixels[light_row + column].to_array());
            export.pixels[to + column * 4..to + column * 4 + 4].copy_from_slice(&pixel);
        }
    }
}

/// The straight RGBA pixel that reads `dark` over black and `light` over white.
fn unmatte(dark: [u8; 4], light: [u8; 4]) -> [u8; 4] {
    let gap = (0..3).map(|channel| i32::from(light[channel]) - i32::from(dark[channel])).sum::<i32>() as f32 / 3.0;
    let alpha = (255.0 - gap).clamp(0.0, 255.0);
    if alpha < 0.5 {
        return [0; 4];
    }
    let colour = |channel: usize| (f32::from(dark[channel]) * 255.0 / alpha).round().min(255.0) as u8;
    [colour(0), colour(1), colour(2), alpha.round() as u8]
}

/// Returns the camera and saves the image: to the path picked before the export, or as a download in the browser.
fn finish(app: &mut MaterialCraftApp) {
    let Some(export) = app.graph.view_export.take() else { return };
    app.ui.graph_camera = export.camera;
    let bytes = match craft_automation::screenshot::encode_png(export.size[0], export.size[1], &export.pixels) {
        Ok(bytes) => bytes,
        Err(error) => return app.toast(format!("{}: {error}", tr("Couldn't export the graph view")), true),
    };
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = &export.path {
        match materialcraft_engine::formats::write_atomic(std::path::Path::new(path), &bytes) {
            Ok(()) => app.toast(format!("{} {path}", tr("Saved")), false),
            Err(error) => app.toast(format!("{}: {error}", tr("Couldn't export the graph view")), true),
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let request = save_request(&export.name);
        crate::native_dialogs::save(app, request, bytes, crate::native_dialogs::Then::Download);
    }
}

/// The save dialog of the export: a PNG named after the graph.
pub(crate) fn save_request(name: &str) -> craft_host::PickRequest {
    craft_host::PickRequest::save("export").title(tr("Save Image")).file_name(format!("{name}.png")).filter(tr("Portable Network Graphics"), &["png"])
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_graph_too_large_for_rgba_leaves_the_camera_and_export_available_for_retry() {
        use super::{DocRect, MaterialCraftApp, request};

        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        let camera = app.ui.graph_camera;
        app.graph.extent_graph = Some((app.session.document_id, app.session.graph));
        app.graph.view = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let side = f64::from(u32::MAX);
        app.graph.extent = DocRect::new(0.0, 0.0, side, side);

        request(&mut app, None);

        assert!(app.graph.view_export.is_none());
        assert_eq!(app.ui.graph_camera, camera);
        assert_eq!(app.status, super::tr("The graph view is too large to export at 1:1"));

        app.graph.extent = DocRect::new(0.0, 0.0, 320.5, 96.0);
        request(&mut app, None);

        let export = app.graph.view_export.as_ref().expect("smaller graph can export");
        assert_eq!(export.size, [321, 96]);
        assert_eq!(export.pixels.len(), 321 * 96 * 4);
    }

    #[test]
    fn unmatting_recovers_colour_and_opacity() {
        // Opaque, clear, and half-covered red: 128·(1, 0, 0) over black, plus 127 over white
        assert_eq!(super::unmatte([40, 50, 60, 255], [40, 50, 60, 255]), [40, 50, 60, 255]);
        assert_eq!(super::unmatte([0, 0, 0, 255], [255, 255, 255, 255]), [0; 4]);
        assert_eq!(super::unmatte([128, 0, 0, 255], [255, 127, 127, 255]), [255, 0, 0, 128]);
    }
}
