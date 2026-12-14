//! Row 1's "Export the full graph view at 1:1 resolution" (`ui.graph.exportView`): the material graph's canvas, all
//! of it, as a PNG with one graph unit per pixel. The canvas shows the graph a window-sized tile at a time at 1:1;
//! a capture of each tile's frame goes into the image, and the camera returns to where it was.

use craft_behavior::kurbo::Rect as DocRect;
use craft_ui::runtime::windows::{ScreenshotSlot, WindowHost};

use crate::MaterialCraftApp;
use crate::i18n::tr;
use crate::state::GraphCamera;

/// The frames a tile's camera is shown before its capture: the canvas draws it, then its node faces arrive.
const SETTLE_FRAMES: u8 = 2;

/// The largest window capture a tile takes, in bytes.
const MAX_CAPTURE_BYTES: usize = 512 << 20;

/// An export under way.
pub(crate) struct ViewExport {
    /// The graph's extent the image covers, in graph units: one pixel each.
    extent: DocRect,
    /// The image's size in pixels, and its RGBA pixels.
    size: [usize; 2],
    pixels: Vec<u8>,
    /// Each tile's top-left in the image, in pixels, and the tile size the canvas shows.
    tiles: Vec<[usize; 2]>,
    tile: [usize; 2],
    next: usize,
    /// Frames left before the next tile's capture, and the capture awaited.
    settle: u8,
    capture: Option<ScreenshotSlot>,
    /// The camera to return to, the file name to offer and the path an automation request writes to.
    camera: GraphCamera,
    name: String,
    path: Option<String>,
}

/// Starts the export of the open material graph's whole view; false when there is nothing to export.
pub(crate) fn start(app: &mut MaterialCraftApp, ctx: &egui::Context, path: Option<String>) -> bool {
    let extent = app.graph.extent;
    let view = app.graph.view;
    let ppp = f64::from(ctx.pixels_per_point());
    let Ok(graph) = app.session.graph() else { return false };
    if app.graph.view_export.is_some() || extent.area() <= 0.0 || !view.is_positive() {
        return false;
    }

    let size = [extent.width().ceil() as usize, extent.height().ceil() as usize];
    let tile = [(f64::from(view.width()) * ppp).floor().max(1.0) as usize, (f64::from(view.height()) * ppp).floor().max(1.0) as usize];
    let tiles = (0..size[1]).step_by(tile[1]).flat_map(|y| (0..size[0]).step_by(tile[0]).map(move |x| [x, y])).collect();
    app.graph.view_export = Some(ViewExport {
        extent,
        pixels: vec![0; size[0] * size[1] * 4],
        size,
        tiles,
        tile,
        next: 0,
        settle: SETTLE_FRAMES,
        capture: None,
        camera: app.ui.graph_camera,
        name: graph.name.clone(),
        path,
    });
    // A big graph takes a tile per frame or two for a while
    app.toast(tr("Exporting the graph view at 1:1..."), false);
    true
}

/// Advances a running export by one frame: shows the next tile, captures it, and saves the image after the last.
pub(crate) fn step(app: &mut MaterialCraftApp, ctx: &egui::Context) {
    let Some(export) = app.graph.view_export.as_mut() else { return };
    ctx.request_repaint();
    let ppp = ctx.pixels_per_point();
    let Some(&[x, y]) = export.tiles.get(export.next) else { return };
    // The tile's top-left at the canvas's top-left, one graph unit per pixel
    app.ui.graph_camera = GraphCamera { pan: [export.extent.x0 + x as f64, export.extent.y0 + y as f64], zoom: 1.0 / ppp, center_anchor: None };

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
    let origin = [(app.graph.view.min.x * ppp).round() as usize, (app.graph.view.min.y * ppp).round() as usize];
    paste(export, &image, origin, [x, y]);
    export.next += 1;
    export.settle = SETTLE_FRAMES;
    export.capture = None;
    if export.next == export.tiles.len() {
        finish(app);
    }
}

/// Copies the tile at `at` in the image out of the window capture, where the canvas starts at `origin`.
fn paste(export: &mut ViewExport, image: &egui::ColorImage, origin: [usize; 2], at: [usize; 2]) {
    let [width, height] = export.size;
    let columns = export.tile[0].min(width - at[0]).min(image.size[0].saturating_sub(origin[0]));
    let rows = export.tile[1].min(height - at[1]).min(image.size[1].saturating_sub(origin[1]));
    for row in 0..rows {
        let from = (origin[1] + row) * image.size[0] + origin[0];
        let to = ((at[1] + row) * width + at[0]) * 4;
        for (column, pixel) in image.pixels[from..from + columns].iter().enumerate() {
            export.pixels[to + column * 4..to + column * 4 + 4].copy_from_slice(&pixel.to_array());
        }
    }
}

/// Returns the camera and saves the image: to the automation request's path, else where the person picks.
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
        return;
    }
    let request = craft_host::PickRequest::save("export").file_name(format!("{}.png", export.name)).filter("PNG", &["png"]);
    crate::native_dialogs::save(app, request, bytes, crate::native_dialogs::Then::Download);
}
